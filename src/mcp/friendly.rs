//! Gegevens van PadPlay in een vorm die een taalmodel makkelijk leest en schrijft: kleuren als
//! "#ff8800" en pads als "r1c1" (rij van boven, kolom van links), "top1", "right1" of "logo".

use crate::device::{Pad, Rgb};
use crate::lights::fx::MAX_STOPS;
use anyhow::{Context, bail};
use serde_json::{Map, Value, json};

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

pub fn parse_color(s: &str) -> anyhow::Result<Rgb> {
    let named = match s.trim().to_lowercase().as_str() {
        "red" | "rood" => Some((255, 0, 0)),
        "orange" | "oranje" => Some((255, 110, 0)),
        "yellow" | "geel" => Some((255, 220, 0)),
        "green" | "groen" => Some((0, 255, 0)),
        "cyan" => Some((0, 220, 255)),
        "blue" | "blauw" => Some((0, 60, 255)),
        "purple" | "paars" => Some((150, 0, 255)),
        "pink" | "roze" => Some((255, 0, 140)),
        "magenta" => Some((255, 0, 255)),
        "white" | "wit" => Some((255, 255, 255)),
        "black" | "off" | "zwart" | "uit" => Some((0, 0, 0)),
        _ => None,
    };
    if let Some((r, g, b)) = named {
        return Ok(Rgb::new(r, g, b));
    }
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("'{s}' is not a color. Use \"#rrggbb\", for example \"#ff0080\"");
    }
    let n = u32::from_str_radix(h, 16)?;
    Ok(Rgb::new((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

pub fn pad_text(p: Pad) -> String {
    match (p.grid_pos(), p.top_index(), p.right_index()) {
        (Some((c, r)), _, _) => format!("r{}c{}", r + 1, c + 1),
        (_, Some(i), _) => format!("top{}", i + 1),
        (_, _, Some(i)) => format!("right{}", i + 1),
        _ if (p.x, p.y) == (9, 9) => "logo".into(),
        _ => format!("x{}y{}", p.x, p.y),
    }
}

pub fn parse_pad(s: &str) -> anyhow::Result<Pad> {
    let t = s.trim().to_lowercase();
    let num = |x: &str| x.parse::<u8>().ok().filter(|n| (1..=8).contains(n)).map(|n| n - 1);
    let found = if t == "logo" {
        Some(Pad::new(9, 9))
    } else if let Some(n) = t.strip_prefix("top") {
        num(n).map(Pad::top)
    } else if let Some(n) = t.strip_prefix("right") {
        num(n).map(Pad::right)
    } else if let Some((x, y)) = t.strip_prefix('x').and_then(|r| r.split_once('y')) {
        x.parse().ok().zip(y.parse().ok()).filter(|&(x, y): &(u8, u8)| x < 10 && y < 10).map(|(x, y)| Pad::new(x, y))
    } else {
        t.strip_prefix('r').and_then(|r| r.split_once('c')).and_then(|(r, c)| Some(Pad::grid(num(c)?, num(r)?)))
    };
    found.with_context(|| format!("'{s}' is not a pad. Use r1c1 (top-left) to r8c8 (bottom-right), top1-top8, right1-right8 or logo"))
}

/// Een pad op het speelveld (geen randknop).
pub fn parse_grid_pad(s: &str) -> anyhow::Result<Pad> {
    let p = parse_pad(s)?;
    anyhow::ensure!(p.is_grid(), "'{s}' is an edge button; use a pad from r1c1 to r8c8");
    Ok(p)
}

fn keys_are(o: &Map<String, Value>, keys: &[&str]) -> bool {
    o.len() == keys.len() && keys.iter().all(|k| o.get(*k).is_some_and(Value::is_u64))
}

/// Van PadPlay naar het model.
pub fn show(v: Value) -> Value {
    match v {
        Value::Object(o) if keys_are(&o, &["r", "g", "b"]) => serde_json::from_value(Value::Object(o.clone())).map_or(Value::Object(o), |c| json!(hex(c))),
        Value::Object(o) if keys_are(&o, &["x", "y"]) => serde_json::from_value(Value::Object(o.clone())).map_or(Value::Object(o), |p| json!(pad_text(p))),
        Value::Object(o) if o.len() == 2 && o.get("n").is_some_and(Value::is_u64) && o.get("colors").is_some_and(Value::is_array) => {
            let n = o["n"].as_u64().unwrap_or(0) as usize;
            Value::Array(o["colors"].as_array().into_iter().flatten().take(n).cloned().map(show).collect())
        }
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, show(v))).collect()),
        Value::Array(l) => Value::Array(l.into_iter().map(show).collect()),
        // Onnodig lange kommagetallen kosten het model alleen maar ruimte.
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(0.0);
            let short = (x * 1e4).round() / 1e4;
            if short == short.trunc() && short.abs() < 1e9 { json!(short as i64) } else { json!(short) }
        }
        v => v,
    }
}

/// Van het model terug naar PadPlay.
pub fn read(v: Value) -> Value {
    fn stops(l: Vec<Value>) -> Value {
        let mut colors: Vec<Value> = l.into_iter().take(MAX_STOPS).map(read).collect();
        let n = colors.len();
        colors.resize(MAX_STOPS, json!({"r":0,"g":0,"b":0}));
        json!({"n": n, "colors": colors})
    }
    match v {
        Value::String(s) if s.len() == 7 && s.starts_with('#') => parse_color(&s).map_or(Value::String(s), |c| json!({"r":c.r,"g":c.g,"b":c.b})),
        Value::String(s) if looks_like_pad(&s) => parse_pad(&s).map_or(Value::String(s), |p| json!({"x":p.x,"y":p.y})),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, v)| {
                    let v = match v {
                        Value::Array(l) if k == "stops" => stops(l),
                        v => read(v),
                    };
                    (k, v)
                })
                .collect(),
        ),
        Value::Array(l) => Value::Array(l.into_iter().map(read).collect()),
        v => v,
    }
}

/// Alleen precies de korte vormen, zodat een gewone naam nooit per ongeluk een pad wordt.
fn looks_like_pad(s: &str) -> bool {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(|c| (b'1'..=b'8').contains(c));
    match b.len() {
        4 if b[0] == b'r' && b[2] == b'c' => digit(1) && digit(3),
        4 if s.starts_with("top") => digit(3),
        4 if b[0] == b'x' && b[2] == b'y' => b[1].is_ascii_digit() && b[3].is_ascii_digit(),
        4 => s == "logo",
        6 if s.starts_with("right") => digit(5),
        _ => false,
    }
}

/// Een waarde inkorten tot hij past: lange lijsten worden een paar voorbeelden plus het aantal.
pub fn fit(v: &Value, max: usize) -> String {
    for keep in [usize::MAX, 60, 24, 10, 4, 2, 1] {
        let t = shorten(v, keep, 0).to_string();
        if t.len() <= max {
            return t;
        }
    }
    let t = shorten(v, 1, 4).to_string();
    let end = (0..=max.min(t.len())).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0);
    format!("{}… (cut off; ask for a deeper path)", &t[..end])
}

fn shorten(v: &Value, keep: usize, depth: usize) -> Value {
    if depth > 7 {
        return match v {
            Value::Object(_) => json!("{…}"),
            Value::Array(l) => json!(format!("[{} items]", l.len())),
            v => v.clone(),
        };
    }
    match v {
        Value::Array(l) if l.len() > keep => {
            let mut out: Vec<Value> = l.iter().take(keep).map(|x| shorten(x, keep, depth + 1)).collect();
            out.push(json!(format!("… {} more; read them with path and offset", l.len() - keep)));
            Value::Array(out)
        }
        Value::Array(l) => Value::Array(l.iter().map(|x| shorten(x, keep, depth + 1)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), shorten(x, keep, depth + 1))).collect()),
        Value::String(s) if keep < 24 && s.chars().count() > 200 => json!(s.chars().take(200).collect::<String>() + "…"),
        v => v.clone(),
    }
}

/// Eén wijziging in een waarde: `op` is set, insert of remove, `path` zoals "/groups/3/color".
pub fn edit(root: &mut Value, op: &str, path: &str, value: Option<Value>) -> anyhow::Result<()> {
    let path = path.trim();
    anyhow::ensure!(path.starts_with('/'), "a path starts with '/', for example /groups/3/color (got '{path}')");
    let (parent, last) = path.rsplit_once('/').unwrap_or(("", path));
    let last = last.replace("~1", "/").replace("~0", "~");
    let spot = root.pointer_mut(parent).with_context(|| format!("'{parent}' does not exist"))?;
    let need = || value.clone().context("this edit needs a value");
    match (spot, op) {
        (Value::Object(o), "set" | "insert") => {
            // Wat er niet is zou stil genegeerd worden; dan denkt het model dat het gelukt is.
            anyhow::ensure!(
                op == "insert" || o.contains_key(&last),
                "'{last}' does not exist here. It has: {}. Use op 'insert' for an optional field",
                o.keys().cloned().collect::<Vec<_>>().join(", ")
            );
            o.insert(last, need()?);
        }
        (Value::Object(o), "remove") => {
            o.remove(&last).with_context(|| format!("'{last}' does not exist here"))?;
        }
        (Value::Array(l), "insert") if last == "-" => l.push(need()?),
        (Value::Array(l), op) => {
            let i: usize = last.parse().with_context(|| format!("'{last}' is not a position in a list (use 0 to {}, or - to add at the end)", l.len().saturating_sub(1)))?;
            let max = if op == "insert" { l.len() + 1 } else { l.len() };
            anyhow::ensure!(i < max, "position {i} does not exist; this list has {} items", l.len());
            match op {
                "set" => l[i] = need()?,
                "insert" => l.insert(i, need()?),
                "remove" => drop(l.remove(i)),
                _ => bail!("op must be set, insert or remove"),
            }
        }
        (_, "set" | "insert" | "remove") => bail!("'{parent}' is a single value, not a list or object"),
        _ => bail!("op must be set, insert or remove"),
    }
    Ok(())
}

/// Een pad op een andere computer: alleen al kijken of het bestaat, meldt Windows bij die computer aan.
pub fn elsewhere(path: &str) -> bool {
    path.trim_start().replace('/', "\\").starts_with("\\\\")
}

/// Een bestaand bestand of map op deze computer, zoals de gebruiker het noemde.
pub fn local_file(path: &str) -> anyhow::Result<std::path::PathBuf> {
    anyhow::ensure!(!elsewhere(path), "'{path}' is on another computer; only files on this computer can be used");
    let f = std::path::PathBuf::from(path);
    anyhow::ensure!(f.is_absolute() && f.exists(), "'{path}' does not exist. Give the full path");
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::{LightFx, Shape, fx::Stops};

    #[test]
    fn values_survive_the_round_trip() {
        let fx = LightFx { stops: Stops::from_slice(&[Rgb::new(1, 2, 3), Rgb::WHITE]), drawing_edge_color: Some(Rgb::CYAN), ..LightFx::new(Shape::Ripple, Rgb::new(255, 136, 0)) };
        let v = show(serde_json::to_value(fx).unwrap());
        assert_eq!((&v["color"], &v["stops"]), (&json!("#ff8800"), &json!(["#010203", "#ffffff"])));
        assert_eq!(serde_json::from_value::<LightFx>(read(v)).unwrap(), fx);
        for i in 0..100 {
            let p = Pad::from_index(i).unwrap();
            assert_eq!(parse_pad(&pad_text(p)).unwrap(), p);
            assert_eq!(serde_json::from_value::<Pad>(read(show(json!(p)))).unwrap(), p);
        }
        assert_eq!(parse_pad("r1c1").unwrap(), Pad::grid(0, 0));
        assert_eq!(read(json!("r9c1")), json!("r9c1"));
        assert!(parse_pad("r9c1").is_err() && parse_color("#12").is_err());
    }

    #[test]
    fn edits_say_what_is_wrong() {
        let mut v = json!({"a": [1, 2], "b": {"c": 1}});
        edit(&mut v, "set", "/a/1", Some(json!(5))).unwrap();
        edit(&mut v, "insert", "/a/-", Some(json!(6))).unwrap();
        edit(&mut v, "remove", "/a/0", None).unwrap();
        assert_eq!(v["a"], json!([5, 6]));
        assert!(edit(&mut v, "set", "/b/x", Some(json!(1))).unwrap_err().to_string().contains("It has: c"));
        assert!(edit(&mut v, "set", "/a/9", Some(json!(1))).is_err());
        assert!(edit(&mut v, "set", "/z/9", Some(json!(1))).is_err());
        assert!(edit(&mut v, "frob", "/a/0", None).is_err());
    }

    #[test]
    fn long_answers_are_shortened_and_say_so() {
        let v = json!({"list": (0..5000).collect::<Vec<_>>()});
        let t = fit(&v, 500);
        assert!(t.len() <= 500 && t.contains("more; read them with path"), "{t}");
        assert_eq!(fit(&json!({"a": 1}), 500), r#"{"a":1}"#);
    }

    #[test]
    fn files_on_other_computers_are_never_touched() {
        for p in [r"\\server\share\x.wav", "//server/share", r"\/server\x", r" \\?\C:\x"] {
            assert!(elsewhere(p) && local_file(p).is_err(), "{p}");
        }
        assert!(!elsewhere(r"C:\Muziek\x.wav") && local_file("x.wav").is_err());
    }
}
