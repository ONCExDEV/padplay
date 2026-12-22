//! Lichteffecten: zoeken, bekijken en nameten, zelf ontwerpen en tekenen.

use super::friendly::{hex, parse_color, parse_grid_pad, read, show};
use super::tools::{Args, Out, State};
use crate::config::Config;
use crate::device::{Frame, Pad, Rgb};
use crate::lights::drawing::{self, DrawFrame, Drawing};
use crate::lights::edge::{self, EDGE_COUNT};
use crate::lights::fx::{MAX_LENGTH, MAX_TIMING};
use crate::lights::presets::{self, Category, LightFavorite, Preset, UserPreset};
use crate::lights::{LayerOrder, LightEngine, LightFx};
use anyhow::{Context, bail, ensure};
use serde_json::{Value, json};

const FPS: f64 = 30.0;
/// Langste stuk van een licht dat bekeken wordt (s).
const LOOK: f64 = 12.0;
/// Meer lagen op één pad is niet meer te volgen.
const MAX_LAYERS: usize = 12;

/// Een licht dat ergens op kan: een of meer lagen.
#[derive(Clone)]
pub struct Look {
    pub name: String,
    pub layers: Vec<LightFx>,
    pub order: LayerOrder,
    preset: Option<&'static Preset>,
    /// Zelf gekozen kleur, in plaats van die van de pad.
    color: Option<Rgb>,
}

impl Look {
    fn own(name: impl Into<String>, layers: Vec<LightFx>, order: LayerOrder) -> Self {
        Self { name: name.into(), layers, order, preset: None, color: None }
    }

    /// De lagen voor een pad met deze kleur.
    pub fn on(&self, pad: Rgb) -> Vec<LightFx> {
        match self.preset {
            Some(p) => p.apply_all(self.color.unwrap_or(pad)),
            None => self.layers.clone(),
        }
    }
}

/// Engelse zoekwoorden naar de Nederlandse namen in de lijst.
fn translate(word: &str) -> Option<&'static str> {
    Some(match word {
        "rainbow" => "regenboog",
        "fire" | "flame" | "flames" => "vuur",
        "wave" | "waves" => "golf",
        "circle" => "cirkel",
        "ring" => "ring",
        "rain" => "regen",
        "snow" => "sneeuw",
        "heart" => "hart",
        "star" | "stars" => "ster",
        "line" | "lines" => "lijn",
        "cross" => "kruis",
        "corner" | "corners" => "hoek",
        "row" => "rij",
        "column" => "kolom",
        "spin" | "rotate" | "rotating" | "turning" => "draai",
        "spiral" => "spiraal",
        "diamond" => "ruit",
        "square" => "vierkant",
        "explosion" | "explode" => "explosie",
        "firework" | "fireworks" => "vuurwerk",
        "lightning" => "bliksem",
        "snake" => "slang",
        "ocean" | "sea" => "oceaan",
        "flower" => "bloem",
        "sun" => "zon",
        "moon" => "maan",
        "slow" => "langzaam",
        "fast" => "snel",
        "white" => "wit",
        "red" => "rood",
        "blue" => "blauw",
        "green" => "groen",
        "yellow" => "geel",
        "purple" => "paars",
        "pink" => "roze",
        "inward" | "inwards" => "naar binnen",
        "outward" | "outwards" => "naar buiten",
        "bounce" => "stuiter",
        "random" => "willekeurig",
        "drops" | "falling" => "vallen",
        "stripes" => "strepen",
        "chess" | "checkerboard" => "schaakbord",
        "clock" => "klok",
        "smiley" | "face" => "smiley",
        "drum" => "drums",
        _ => return None,
    })
}

fn category_names() -> impl Iterator<Item = Category> {
    Category::PATTERNS.into_iter().chain(Category::CLASSIC)
}

pub fn categories() -> Vec<String> {
    category_names().map(|c| c.name().to_string()).collect()
}

/// Hoe een licht in één regel te beschrijven is.
pub fn describe(layers: &[LightFx], order: LayerOrder) -> String {
    let one = |f: &LightFx| {
        let colors = f.colors().iter().take(4).map(|c| hex(*c)).collect::<Vec<_>>().join("/");
        format!("{:?} {:?} {colors}", f.shape, f.palette)
    };
    match layers {
        [] => "no light".into(),
        [f] => one(f),
        l => l.iter().map(one).collect::<Vec<_>>().join(if order.is_together() { " + " } else { " then " }),
    }
}

pub fn find(st: &State, a: &Args) -> anyhow::Result<Out> {
    let query = a.text("query").unwrap_or_default().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let (limit, offset) = (a.count("limit", 20).clamp(1, 60), a.count("offset", 0));
    let source = a.text("source").unwrap_or_else(|| "all".into());
    let cat = a.text("category");
    if let Some(c) = &cat {
        ensure!(categories().iter().any(|n| n.eq_ignore_ascii_case(c)), "unknown category '{c}'. Choose one of: {}", categories().join(", "));
    }
    let hit = |text: &str| {
        let t = text.to_lowercase();
        words.iter().all(|w| t.contains(w) || translate(w).is_some_and(|d| t.contains(d)))
    };
    let mut rows: Vec<String> = Vec::new();
    let cfg = Config::load();
    if cat.is_none() && matches!(source.as_str(), "all" | "own") {
        let own = cfg.user_presets.iter().map(|p| (format!("own:{}", p.name), describe(&[p.fx], LayerOrder::Together)));
        let fav = cfg.light_favorites.iter().map(|f| (format!("fav:{}", f.name), describe(&f.layers, f.order)));
        let drawn = cfg.drawings.iter().map(|d| (format!("draw:{}", d.id), format!("drawing '{}', {} frames", d.name, d.frames.len())));
        rows.extend(own.chain(fav).chain(drawn).filter(|(r, t)| hit(&format!("{r} {t}"))).map(|(r, t)| format!("{r} | {t}")));
    }
    if cat.is_none() && source == "projects" {
        let list = st.project_lights();
        rows.extend(list.iter().filter(|l| l.listed && hit(&l.drawing.name)).map(|l| format!("project:{} | {} | {} frames", l.drawing.id, l.drawing.name, l.drawing.frames.len())));
    }
    if matches!(source.as_str(), "all" | "builtin") {
        for (i, p) in presets::all().iter().enumerate() {
            let words_ok = words.iter().all(|w| p.matches(w) || translate(w).is_some_and(|d| p.matches(d)));
            if words_ok && cat.as_ref().is_none_or(|c| p.category.name().eq_ignore_ascii_case(c)) {
                let look = p.apply_all(Rgb::CYAN);
                rows.push(format!("b{i} | {} | {} | {}{}", p.name, p.category.name(), describe(&look, LayerOrder::Together), if p.pad_color { " (uses the pad color)" } else { "" }));
            }
        }
    }
    let total = rows.len();
    if total == 0 {
        return Ok(Out::text(format!(
            "Nothing found for '{query}'. Names are Dutch; try one simple word (golf, regenboog, vuur, ring, lijn, spiraal, hart, regen, ster) or a category: {}. Or design your own with save_light or draw_light.",
            categories().join(", ")
        )));
    }
    let shown: Vec<String> = rows.into_iter().skip(offset).take(limit).collect();
    ensure!(!shown.is_empty(), "offset {offset} is past the end ({total} found)");
    let more = if offset + shown.len() < total { format!("\n… {} more, use offset {}", total - offset - shown.len(), offset + shown.len()) } else { String::new() };
    Ok(Out::text(format!("{total} lights found. Use the first part of a line as 'light' in other tools.\n{}{more}", shown.join("\n"))))
}

/// Een licht opzoeken: "b12", "own:naam", "fav:naam", "draw:nummer", "project:nummer".
fn by_ref(st: &State, cfg: &Config, r: &str) -> anyhow::Result<Look> {
    let r = r.trim();
    let missing = || format!("light '{r}' does not exist. Search with find_lights and use the first part of a line, for example b120");
    if let Some((kind, name)) = r.split_once(':') {
        let id = || name.trim().parse::<u32>().with_context(missing);
        return Ok(match kind {
            "own" => cfg.user_presets.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())).map(|p| Look::own(&p.name, vec![p.fx], LayerOrder::Together)).with_context(missing)?,
            "fav" => cfg.light_favorites.iter().find(|f| f.name.eq_ignore_ascii_case(name.trim())).map(|f| Look::own(&f.name, f.layers.clone(), f.order)).with_context(missing)?,
            "draw" => {
                let id = id()?;
                let d = cfg.drawings.iter().find(|d| d.id == id).with_context(missing)?;
                Look::own(&d.name, vec![LightFx::drawn(id)], LayerOrder::Together)
            }
            "project" => {
                let id = id()?;
                let l = st.project_lights();
                let d = l.iter().flat_map(|l| std::iter::once(&l.drawing).chain(&l.edge)).find(|d| d.id == id).with_context(missing)?;
                Look::own(&d.name, vec![LightFx::drawn(id)], LayerOrder::Together)
            }
            _ => bail!(missing()),
        });
    }
    let p = match r.strip_prefix('b').and_then(|n| n.parse::<usize>().ok()) {
        Some(i) => presets::all().get(i),
        None => presets::all().iter().find(|p| p.name.eq_ignore_ascii_case(r)),
    };
    let p = p.with_context(missing)?;
    Ok(Look { name: p.name.clone(), layers: p.apply_all(Rgb::CYAN), order: LayerOrder::Together, preset: Some(p), color: None })
}

/// De velden die een laag kan hebben.
fn fields() -> Vec<String> {
    let full = LightFx {
        pattern: 1,
        drawing_grid_color: Some(Rgb::BLACK),
        drawing_edge_color: Some(Rgb::BLACK),
        drawing_recolor: true,
        anchor: 1,
        spill: true,
        freeze: 0.5,
        held: true,
        ..Default::default()
    };
    match serde_json::to_value(full) {
        Ok(Value::Object(o)) => o.into_iter().map(|x| x.0).collect(),
        _ => Vec::new(),
    }
}

/// Klopt deze laag (zonder `from`)?
#[cfg(test)]
pub fn check_layer(v: &Value) -> anyhow::Result<()> {
    layer(&|_| bail!("from"), v).map(drop)
}

/// Een laag van de AI. `start` zoekt het licht op waar hij van uitgaat.
fn layer(start: &dyn Fn(&str) -> anyhow::Result<Look>, v: &Value) -> anyhow::Result<Vec<LightFx>> {
    let Value::Object(o) = v else { bail!("each layer is an object, for example {{\"shape\":\"Ripple\",\"color\":\"#00ff88\"}}") };
    let known = fields();
    for k in o.keys().filter(|k| *k != "from") {
        ensure!(known.contains(k), "a layer has no field '{k}'. It can have: from, {}", known.join(", "));
    }
    let mut out = match o.get("from").and_then(Value::as_str) {
        Some(r) => start(r)?.layers,
        None => vec![LightFx::default()],
    };
    for fx in &mut out {
        let mut now = serde_json::to_value(*fx)?;
        for (k, x) in o.iter().filter(|(k, _)| *k != "from") {
            // Kleuren mogen ook met hun naam.
            let named = x.as_str().filter(|_| k.contains("color") && k != "color_speed").map(parse_color).transpose()?.map(|c| json!(c));
            let x = match (named, k.as_str()) {
                (Some(c), _) => c,
                (None, "anchor") if x.is_string() => {
                    let (c, r) = parse_grid_pad(x.as_str().unwrap_or(""))?.grid_pos().unwrap_or((0, 0));
                    json!(r * 8 + c + 1)
                }
                (None, "stops") => {
                    let l = x.as_array().context("stops is a list of colors")?;
                    let l = l.iter().map(|c| c.as_str().context("stops is a list of colors").and_then(parse_color).map(|c| json!(hex(c)))).collect::<Result<Vec<_>, _>>()?;
                    read(json!({"stops": l}))["stops"].clone()
                }
                (None, _) => read(x.clone()),
            };
            now[k.as_str()] = x;
        }
        *fx = tidy(serde_json::from_value(now).map_err(|e| anyhow::anyhow!("this layer is not valid: {e}. See guide topic lights"))?);
    }
    Ok(out)
}

/// Waarden binnen de grenzen van de app houden.
pub fn tidy(mut f: LightFx) -> LightFx {
    let c = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
    f.speed = c(f.speed, 0.25, 4.0, 1.0);
    f.size = c(f.size, 0.5, 4.0, 1.0);
    f.brightness = c(f.brightness, 0.1, 1.0, 1.0);
    f.length = c(f.length, 0.0, MAX_LENGTH, 0.0);
    f.color_speed = c(f.color_speed, 0.0, 8.0, 1.0);
    for t in [&mut f.delay, &mut f.fade_in, &mut f.fade_out] {
        *t = c(*t, 0.0, MAX_TIMING, 0.0);
    }
    f.pulse_rate = c(f.pulse_rate, 0.0, 20.0, 0.0);
    for t in [&mut f.pulse_depth, &mut f.flicker, &mut f.saturation, &mut f.freeze, &mut f.edge_low] {
        *t = c(*t, 0.0, 1.0, 0.0);
    }
    f.hue_drift = c(f.hue_drift, -720.0, 720.0, 0.0);
    f.latch = f.latch.min(crate::lights::fx::LATCH_GROUPS);
    f.anchor = f.anchor.min(64);
    f
}

/// Het licht uit een aanroep: `light` (bestaand) of `layers` (zelf ontworpen).
pub fn from_args(st: &State, a: &Args) -> anyhow::Result<Look> {
    let cfg = Config::load();
    drawing::register_all(&cfg.drawings);
    let color = a.text("color").map(|c| parse_color(&c)).transpose()?;
    let mut look = match (a.text("light"), a.get("layers")) {
        (Some(r), None) => by_ref(st, &cfg, &r)?,
        (None, Some(l)) => {
            let list = match l {
                Value::Array(l) => l.clone(),
                one @ Value::Object(_) => vec![one.clone()],
                _ => bail!("layers is a list of objects"),
            };
            let mut layers = Vec::new();
            for v in &list {
                layers.extend(layer(&|r| by_ref(st, &cfg, r), v)?);
            }
            ensure!((1..=MAX_LAYERS).contains(&layers.len()), "a light has 1 to {MAX_LAYERS} layers");
            Look::own(a.text("name").unwrap_or_else(|| "New light".into()), layers, LayerOrder::Together)
        }
        (Some(_), Some(_)) => bail!("give either light or layers, not both. To change an existing light, use layers with \"from\""),
        (None, None) => bail!("give a light (from find_lights) or layers (your own design)"),
    };
    if let Some(o) = a.text("order") {
        look.order = match o.to_lowercase().as_str() {
            "together" => LayerOrder::Together,
            "sequential" => LayerOrder::Sequential,
            _ => bail!("order is together or sequential"),
        };
    }
    if let Some(c) = color {
        look.color = Some(c);
        if look.preset.is_none() {
            look.layers.iter_mut().for_each(|f| f.color = c);
        }
    }
    Ok(look)
}

// ---------- bekijken ----------

/// Alle beeldjes van een licht als je op `pad` drukt.
pub fn play(layers: &[LightFx], order: LayerOrder, pad: Pad) -> Vec<Frame> {
    let secs = order.schedule(layers).map(|(at, f)| at + f.wait() + f.preview_duration()).fold(0.1, f64::max).min(LOOK);
    let mut e = LightEngine::new();
    e.set_held(pad, true);
    e.trigger_ordered(layers, pad, 0.0, 1.0, order);
    (0..=(secs * FPS).ceil() as usize)
        .map(|i| {
            let (mut f, now) = (Frame::default(), i as f64 / FPS);
            e.render(&mut f, now, None);
            LightEngine::add_edge_light(&mut f, &e.edge_light(now, false));
            f
        })
        .collect()
}

/// Zoals het oog hem ziet: groen telt zwaarder dan blauw.
fn glow(c: Rgb) -> f32 {
    let [r, g, b] = c.to_f32();
    0.3 * r + 0.55 * g + 0.15 * b
}

fn peak(c: Rgb) -> f32 {
    f32::from(c.r.max(c.g).max(c.b)) / 255.0
}

fn letter(c: Rgb) -> char {
    let v = peak(c);
    if v < 0.04 {
        return '.';
    }
    let lo = f32::from(c.r.min(c.g).min(c.b)) / 255.0;
    let l = if lo > v * 0.65 {
        'W'
    } else {
        match crate::lights::fx::hue_of(c) * 360.0 {
            h if !(14.0..345.0).contains(&h) => 'R',
            h if h < 42.0 => 'O',
            h if h < 72.0 => 'Y',
            h if h < 160.0 => 'G',
            h if h < 200.0 => 'C',
            h if h < 255.0 => 'B',
            h if h < 290.0 => 'P',
            _ => 'M',
        }
    };
    if v < 0.5 { l.to_ascii_lowercase() } else { l }
}

/// Een paar beeldjes naast elkaar als letters: bovenrij, 8 rijen met de rechterkolom.
pub fn letters(frames: &[(f64, &Frame)]) -> String {
    let edges = frames.iter().any(|(_, f)| edge::all().iter().any(|p| !f.get(*p).is_off()));
    let mut out = frames.iter().map(|(t, _)| format!("{:<width$}", format!("{t:.2}s"), width = if edges { 13 } else { 10 })).collect::<String>() + "\n";
    if edges {
        out += &frames.iter().map(|(_, f)| (0..8).map(|i| letter(f.get(Pad::top(i)))).collect::<String>() + " " + &letter(f.get(Pad::new(9, 9))).to_string() + "   ").collect::<String>();
        out.push('\n');
    }
    for r in 0..8 {
        for (_, f) in frames {
            out.extend((0..8).map(|c| letter(f.get(Pad::grid(c, r)))));
            if edges {
                out += &format!(" {}", letter(f.get(Pad::right(r))));
            }
            out += if edges { "   " } else { "  " };
        }
        out.push('\n');
    }
    out
}

/// Een filmstrook: de beeldjes van links naar rechts en van boven naar beneden.
pub fn film(frames: &[&Frame]) -> anyhow::Result<Vec<u8>> {
    const CELL: u32 = 17;
    const GAP: u32 = 14;
    let side = 9 * CELL + GAP;
    let cols = (frames.len() as u32).clamp(1, 4);
    let rows = (frames.len() as u32).div_ceil(cols).max(1);
    let mut img = image::RgbImage::from_pixel(cols * side + GAP, rows * side + GAP, image::Rgb([16, 17, 19]));
    for (i, f) in frames.iter().enumerate() {
        let (x0, y0) = (GAP + (i as u32 % cols) * side, GAP + (i as u32 / cols) * side);
        for row in 0..9u8 {
            for col in 0..9u8 {
                let p = Pad::new(col + 1, 9 - row);
                let c = f.get(p);
                // Een gedoofde pad is op een echte Launchpad donkergrijs, niet weg.
                let on = |v: u8, base: u8| base.max((255.0 * (f32::from(v) / 255.0).powf(0.7)) as u8);
                let base = if p.is_grid() { 38 } else { 26 };
                let px = image::Rgb([on(c.r, base), on(c.g, base), on(c.b, base)]);
                for y in 0..CELL - 3 {
                    for x in 0..CELL - 3 {
                        img.put_pixel(x0 + u32::from(col) * CELL + x, y0 + u32::from(row) * CELL + y, px);
                    }
                }
            }
        }
    }
    png(&img)
}

pub fn png(img: &image::RgbImage) -> anyhow::Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// Wat er te meten valt aan een reeks beeldjes, met raad waar het beter kan.
pub fn check(frames: &[Frame], fps: f64) -> String {
    let pads: Vec<Pad> = Pad::all_grid().collect();
    let lit = |f: &Frame| pads.iter().filter(|p| peak(f.get(**p)) > 0.04).count();
    let counts: Vec<usize> = frames.iter().map(lit).collect();
    let most = counts.iter().copied().max().unwrap_or(0);
    let ever = pads.iter().filter(|p| frames.iter().any(|f| peak(f.get(**p)) > 0.04)).count();
    let edge_ever = edge::all().iter().filter(|p| frames.iter().any(|f| !f.get(**p).is_off())).count();
    let top = frames.iter().flat_map(|f| f.0.iter()).map(|c| peak(*c)).fold(0.0, f32::max);
    let first = frames.iter().position(|f| f.0.iter().any(|c| peak(*c) > 0.15));
    let on = frames.iter().filter(|f| f.0.iter().any(|c| peak(*c) > 0.04)).count();
    // Flitsen: hoe vaak het geheel veel feller en weer donkerder wordt (per seconde).
    let level: Vec<f32> = frames.iter().map(|f| pads.iter().map(|p| glow(f.get(*p))).sum::<f32>() / 64.0).collect();
    let (mut flashes, mut low, mut high, mut up) = (0usize, 0.0f32, 0.0f32, false);
    for &v in &level {
        if up {
            high = high.max(v);
            if v < high - 0.1 {
                (up, low) = (false, v);
            }
        } else {
            low = low.min(v);
            if v > low + 0.1 {
                (up, high) = (true, v);
                flashes += 1;
            }
        }
    }
    let secs = frames.len() as f64 / fps;
    let rate = flashes as f64 / secs.max(1.0);
    let mut out = format!(
        "Measured: lasts {secs:.1} s, light on for {:.0}% of it; brightest lamp {:.0}%; at most {most} of 64 pads lit at once, {ever} different pads used, {edge_ever} edge buttons used; {rate:.1} flashes per second.",
        on as f32 / frames.len().max(1) as f32 * 100.0,
        top * 100.0
    );
    let mut tips = Vec::new();
    match first {
        None => tips.push("nothing is really visible: raise brightness, choose a brighter color or check the shape".to_string()),
        Some(i) if i as f64 / fps > 0.25 => {
            tips.push(format!("the light only starts after {:.2} s; for something you play on the beat it should start at once (lower delay and fade_in)", i as f64 / fps))
        }
        _ => {}
    }
    if first.is_some() && top < 0.6 {
        tips.push("it stays rather dim; on a real Launchpad colors need at least one channel near 255".into());
    }
    if rate > 3.0 && most > 16 {
        tips.push("this flashes more than 3 times per second over a large area, which is unpleasant and can be dangerous for people with photosensitive epilepsy. Make it slower or smaller unless the user asked for it".into());
    }
    out += &if tips.is_empty() { "\nNo problems found: clearly visible and it starts at once.".to_string() } else { format!("\nTips: {}.", tips.join("; ")) };
    out
}

/// Gelijk verdeelde beeldjes uit het deel waar iets te zien is.
fn pick(frames: &[Frame], n: usize, fps: f64) -> Vec<(f64, &Frame)> {
    let seen = |f: &Frame| f.0.iter().any(|c| peak(*c) > 0.04);
    let a = frames.iter().position(seen).unwrap_or(0);
    let b = frames.iter().rposition(seen).unwrap_or(frames.len().saturating_sub(1)).max(a);
    let n = n.min(b - a + 1).max(1);
    (0..n).map(|i| a + if n > 1 { i * (b - a) / (n - 1) } else { 0 }).map(|i| (i as f64 / fps, &frames[i])).collect()
}

/// Verslag van een reeks beeldjes: metingen, letters en een filmstrook.
pub fn report(st: &State, head: &str, frames: &[Frame], fps: f64, picture: bool) -> anyhow::Result<Out> {
    let key = "Letters: R red, O orange, Y yellow, G green, C cyan, B blue, P purple, M pink, W white, . off; small letter = dim. Rows from top to bottom.";
    let shown = pick(frames, 8, fps);
    let few: Vec<_> = pick(frames, 5, fps);
    let mut out = Out::text(format!("{head}\n{}\n{key}\n{}", check(frames, fps), letters(&few)));
    if picture && st.pictures {
        out.text += &format!("The picture shows {} moments, left to right and top to bottom: {}.", shown.len(), shown.iter().map(|(t, _)| format!("{t:.2}s")).collect::<Vec<_>>().join(", "));
        out.pictures.push(film(&shown.iter().map(|x| x.1).collect::<Vec<_>>())?);
    }
    Ok(out)
}

fn preview_look(st: &State, a: &Args, look: &Look, head: &str) -> anyhow::Result<Out> {
    let pad = a.text("pad").map(|p| parse_grid_pad(&p)).transpose()?.unwrap_or(Pad::grid(3, 4));
    let layers = look.on(Rgb::CYAN);
    let frames = play(&layers, look.order, pad);
    let how = if layers.iter().any(|f| f.latched() || f.held) { " It stays on until it is replaced or released; one run is shown." } else { "" };
    report(st, &format!("{head} on pad {}: {}.{how}", super::friendly::pad_text(pad), describe(&layers, look.order)), &frames, FPS, a.flag("picture", true))
}

pub fn preview(st: &State, a: &Args) -> anyhow::Result<Out> {
    let look = from_args(st, a)?;
    let mut out = preview_look(st, a, &look, &format!("'{}'", look.name))?;
    if a.flag("details", false) {
        out.text += &format!("\nLayers: {}", show(json!(look.on(look.color.unwrap_or(Rgb::CYAN)))));
    }
    Ok(out)
}

// ---------- bewaren ----------

fn change_config(st: &State, label: &str, f: impl FnOnce(&mut Config) -> anyhow::Result<String>) -> anyhow::Result<String> {
    let guard = st.write(label, &[Config::path()])?;
    let mut cfg = Config::load();
    let text = f(&mut cfg)?;
    super::data::save_config(&cfg)?;
    drop(guard);
    Ok(text)
}

pub fn save(st: &State, a: &Args) -> anyhow::Result<Out> {
    let name = a.need("name")?;
    ensure!((1..=60).contains(&name.trim().chars().count()), "a name has 1 to 60 characters");
    let look = from_args(st, a)?;
    let layers = look.on(look.color.unwrap_or(Rgb::CYAN));
    let replace = a.flag("replace", false);
    let r = change_config(st, &format!("save light '{name}'"), |cfg| {
        let taken = cfg.user_presets.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) || cfg.light_favorites.iter().any(|f| f.name.eq_ignore_ascii_case(&name));
        ensure!(replace || !taken, "there already is a light called '{name}'. Choose another name, or use replace: true");
        cfg.user_presets.retain(|p| !p.name.eq_ignore_ascii_case(&name));
        cfg.light_favorites.retain(|f| !f.name.eq_ignore_ascii_case(&name));
        // Eén laag is een gewone eigen preset; een combinatie staat bij de favorieten.
        Ok(match &layers[..] {
            [fx] => {
                cfg.user_presets.push(UserPreset { name: name.clone(), fx: *fx });
                format!("own:{name}")
            }
            _ => {
                cfg.light_favorites.push(LightFavorite { name: name.clone(), layers: layers.clone(), order: look.order });
                format!("fav:{name}")
            }
        })
    })?;
    preview_look(st, a, &look, &format!("Saved as {r}. It looks like this"))
}

pub fn delete(st: &State, a: &Args) -> anyhow::Result<Out> {
    let r = a.need("light")?;
    let text = change_config(st, &format!("delete light {r}"), |cfg| {
        let (kind, name) = r.split_once(':').context("only your own lights can be deleted: own:…, fav:… or draw:…")?;
        let before = cfg.user_presets.len() + cfg.light_favorites.len() + cfg.drawings.len();
        match kind {
            "own" => cfg.user_presets.retain(|p| !p.name.eq_ignore_ascii_case(name)),
            "fav" => cfg.light_favorites.retain(|f| !f.name.eq_ignore_ascii_case(name)),
            "draw" => {
                let id: u32 = name.parse().unwrap_or(0);
                if let Some(i) = cfg.drawings.iter().position(|d| d.id == id) {
                    let d = cfg.drawings.remove(i);
                    cfg.drawings_trash.insert(0, d);
                }
            }
            _ => bail!("only your own lights can be deleted: own:…, fav:… or draw:…"),
        }
        ensure!(before > cfg.user_presets.len() + cfg.light_favorites.len() + cfg.drawings.len(), "'{r}' does not exist");
        Ok(format!("Deleted {r}. Use undo to get it back."))
    })?;
    Ok(Out::text(text))
}

/// Letters in een tekening: vaste kleuren, plus wat de AI zelf in `palette` zet.
fn ink(c: char, palette: &Value) -> anyhow::Result<Rgb> {
    if let Some(v) = palette.get(c.to_string()) {
        return parse_color(v.as_str().context("a palette value is a color like \"#ff0000\"")?);
    }
    Ok(match c {
        '.' | ' ' | '-' | '0' => Rgb::BLACK,
        'R' => Rgb::new(255, 0, 0),
        'O' => Rgb::new(255, 110, 0),
        'Y' => Rgb::new(255, 220, 0),
        'G' => Rgb::new(0, 255, 0),
        'C' => Rgb::new(0, 220, 255),
        'B' => Rgb::new(0, 60, 255),
        'P' => Rgb::new(150, 0, 255),
        'M' => Rgb::new(255, 0, 140),
        'W' => Rgb::WHITE,
        c if c.is_ascii_lowercase() => ink(c.to_ascii_uppercase(), palette)?.scale(0.35),
        c => bail!("'{c}' has no color. Add it to palette, for example {{\"{c}\":\"#ff8800\"}}, or use . R O Y G C B P M W"),
    })
}

pub fn draw_frames(v: &Value, palette: &Value) -> anyhow::Result<Vec<DrawFrame>> {
    let list = v.as_array().context("frames is a list, for example [{\"ms\":100,\"rows\":[\"........\", … 8 rows]}]")?;
    ensure!((1..=drawing::MAX_FRAMES).contains(&list.len()), "a drawing has 1 to {} frames", drawing::MAX_FRAMES);
    let mut out = Vec::new();
    for (i, f) in list.iter().enumerate() {
        let at = |what: String| format!("frame {}: {what}", i + 1);
        let rows: Vec<&str> = match f.get("rows").or(Some(f)) {
            Some(Value::Array(r)) => r.iter().filter_map(Value::as_str).collect(),
            Some(Value::String(s)) => s.lines().collect(),
            _ => Vec::new(),
        };
        ensure!(rows.len() == 8, at(format!("needs exactly 8 rows of 8 letters, got {} rows", rows.len())));
        let mut cells = Vec::with_capacity(64);
        for (r, row) in rows.iter().enumerate() {
            let n = row.chars().count();
            ensure!(n == 8, at(format!("row {} needs exactly 8 letters, got {n} ('{row}')", r + 1)));
            for c in row.chars() {
                cells.push(ink(c, palette)?);
            }
        }
        let mut edge = vec![Rgb::BLACK; EDGE_COUNT];
        for (key, side) in [("top", 0), ("right", 1), ("logo", 2)] {
            let Some(t) = f.get(key).and_then(Value::as_str) else { continue };
            let n = t.chars().count();
            let want = if side == 2 { 1 } else { 8 };
            ensure!(n == want, at(format!("{key} needs exactly {want} letter(s), got {n}")));
            for (k, c) in t.chars().enumerate() {
                let p = [Pad::top(k as u8), Pad::right(k as u8), Pad::new(9, 9)][side];
                if let Some(s) = edge::slot(p) {
                    edge[s] = ink(c, palette)?;
                }
            }
        }
        if edge.iter().all(|c| c.is_off()) {
            edge.clear();
        }
        let ms = f.get("ms").and_then(Value::as_f64).unwrap_or(120.0).round() as u32;
        out.push(DrawFrame { cells, ms: ms.clamp(drawing::MIN_FRAME_MS, drawing::MAX_FRAME_MS), edge });
    }
    Ok(out)
}

pub fn draw(st: &State, a: &Args) -> anyhow::Result<Out> {
    let name = a.need("name")?;
    let frames = draw_frames(a.get("frames").unwrap_or(&Value::Null), a.get("palette").unwrap_or(&Value::Null))?;
    let update = a.text("update").map(|u| u.trim_start_matches("draw:").parse::<u32>().context("update is the drawing to replace, like draw:123")).transpose()?;
    let follow = a.flag("from_pad", false);
    let mut d = Drawing { frames, smooth: a.flag("smooth", false), follow_pad: follow, fit_space: false, ..Drawing::new(name.clone()) };
    ensure!(d.has_light(), "this drawing is completely dark");
    if let Some(p) = a.text("anchor") {
        let (c, r) = parse_grid_pad(&p)?.grid_pos().unwrap_or((3, 3));
        d.anchor = (c as i8, r as i8);
    }
    let id = change_config(st, &format!("draw light '{name}'"), |cfg| {
        match update {
            Some(id) => {
                let old = cfg.drawings.iter_mut().find(|d| d.id == id).with_context(|| format!("draw:{id} does not exist"))?;
                d.id = id;
                *old = d.clone();
            }
            None => cfg.drawings.push(d.clone()),
        }
        Ok(d.id.to_string())
    })?;
    drawing::register(&d);
    let look = Look::own(name, vec![LightFx::drawn(d.id)], LayerOrder::Together);
    preview_look(st, a, &look, &format!("Saved as draw:{id}. It looks like this"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::Shape;

    #[test]
    fn every_builtin_light_can_be_measured() {
        // Een greep uit de hele lijst; alles nameten duurt te lang voor een test.
        let all = presets::all();
        let mut invisible = Vec::new();
        for p in all.iter().step_by(all.len() / 150) {
            let layers = p.apply_all(Rgb::new(0, 220, 255));
            let frames = play(&layers, LayerOrder::Together, Pad::grid(3, 4));
            assert!(frames.len() > 1 && frames.len() as f64 <= LOOK * FPS + 2.0, "{}", p.name);
            if check(&frames, FPS).contains("nothing is really visible") {
                invisible.push(&p.name);
            }
        }
        assert!(invisible.is_empty(), "{invisible:?}");
    }

    #[test]
    fn the_check_warns_about_strobes_and_darkness() {
        let white = Frame([Rgb::WHITE; 100]);
        let strobe: Vec<Frame> = (0..60).map(|i| if i % 6 < 3 { white.clone() } else { Frame::default() }).collect();
        let t = check(&strobe, 30.0);
        assert!(t.contains("5.0 flashes per second") && t.contains("epilepsy"), "{t}");
        assert!(check(&vec![Frame::default(); 30], 30.0).contains("nothing is really visible"));
        let calm = play(&[LightFx::new(Shape::Ripple, Rgb::CYAN)], LayerOrder::Together, Pad::grid(3, 4));
        assert!(!check(&calm, FPS).contains("epilepsy"));
    }

    #[test]
    fn a_drawing_in_letters_lands_on_the_right_pads() {
        let rows = json!(["R.......", "........", "........", "........", "........", "........", "........", ".......x"]);
        let f = draw_frames(&json!([{"ms": 50, "rows": rows, "top": "........", "right": "G.......", "logo": "W"}]), &json!({"x": "#010203"})).unwrap();
        assert_eq!((f[0].get(0, 0), f[0].get(7, 7), f[0].ms), (Rgb::new(255, 0, 0), Rgb::new(1, 2, 3), 50));
        assert_eq!(f[0].edge[edge::slot(Pad::right(0)).unwrap()], Rgb::new(0, 255, 0));
        let e = draw_frames(&json!([{"rows": ["R"]}]), &Value::Null).unwrap_err().to_string();
        assert!(e.contains("exactly 8 rows"), "{e}");
        let e = draw_frames(&json!([{"rows": ["?.......", "........", "........", "........", "........", "........", "........", "........"]}]), &Value::Null).unwrap_err().to_string();
        assert!(e.contains("palette"), "{e}");
    }

    #[test]
    fn the_film_strip_is_a_png() {
        let f = Frame::default();
        let png = film(&[&f, &f, &f, &f, &f]).unwrap();
        let img = image::load_from_memory(&png).unwrap();
        assert!(img.width() > img.height());
    }

    #[test]
    fn numbers_from_a_model_are_kept_within_the_limits() {
        let f = tidy(LightFx { speed: 99.0, size: f32::NAN, brightness: -1.0, latch: 200, anchor: 255, ..Default::default() });
        assert_eq!((f.speed, f.size, f.brightness, f.latch, f.anchor), (4.0, 1.0, 0.1, 8, 64));
        assert!(fields().iter().any(|f| f == "freeze") && fields().iter().any(|f| f == "shape"));
    }
}
