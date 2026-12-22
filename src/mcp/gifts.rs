//! Wat de AI aan de gebruiker geeft. De AI zet het klaar in zijn eigen map; pas als de gebruiker in
//! PadPlay op Overnemen klikt, komt het bij zijn eigen covers, lichten of sessies.

use super::covers;
use super::env::{self, EXPORT};
use super::lights::tidy;
use super::music;
use super::tools::{Args, Out, State};
use crate::config::Config;
use crate::lights::drawing::Drawing;
use crate::lights::presets::{LightFavorite, UserPreset};
use crate::lights::{LightFx, Shape};
use crate::mix::source::Source;
use crate::mix::{self, Session};
use crate::samples::{self, Board};
use crate::song::map::SongMap;
use crate::song::versions::display_name;
use crate::util;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const EXT: &str = "van-ai";
/// Hierheen gaat wat al overgenomen of weggegooid is.
const DONE: &str = "gezien";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Gift {
    Light { presets: Vec<UserPreset>, favorites: Vec<LightFavorite>, drawings: Vec<Drawing> },
    Cover { key: String, song: String, name: String, map: Box<SongMap> },
    Session(Session),
    Board(Board),
}

impl Gift {
    pub fn title(&self) -> String {
        match self {
            Gift::Light { presets, favorites, drawings } => {
                presets.iter().map(|p| &p.name).chain(favorites.iter().map(|f| &f.name)).chain(drawings.iter().map(|d| &d.name)).next().cloned().unwrap_or_default()
            }
            Gift::Cover { name, song, .. } => format!("{name} · {song}"),
            Gift::Session(s) => s.name.clone(),
            Gift::Board(b) => b.name.clone(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Gift::Light { .. } => "Licht",
            Gift::Cover { .. } => "Cover",
            Gift::Session(_) => "Looper-sessie",
            Gift::Board(_) => "Samples",
        }
    }
}

// ---------- kant van de AI ----------

pub fn share(st: &State, a: &Args) -> anyhow::Result<Out> {
    let _ = st;
    let gift = match a.need("what")?.as_str() {
        "light" => light(&a.need("light")?)?,
        "cover" => {
            let (t, mut v, i) = covers::pick(a)?;
            let x = v.list.swap_remove(i);
            Gift::Cover { key: t.key(), song: t.display(), name: display_name(&x.name), map: Box::new(x.map) }
        }
        "session" => Gift::Session(music::session(&a.need("session")?)?),
        _ => Gift::Board(music::board(&a.need("board")?)?),
    };
    let to = super::free_export(&format!("{} - {}.{EXT}", gift.kind(), gift.title()));
    util::save_json(&to, &gift)?;
    Ok(Out::text(format!(
        "Ready for the user: {} '{}'. Tell them to open PadPlay > Instellingen > AI and click Overnemen. Nothing in their own PadPlay changes until they do.",
        gift.kind(),
        gift.title()
    )))
}

fn light(r: &str) -> anyhow::Result<Gift> {
    let cfg = Config::load();
    let (kind, name) = r.split_once(':').context("only your own lights can be shared: own:…, fav:… or draw:…. Built-in lights are already in the user's PadPlay")?;
    let missing = || format!("'{r}' does not exist. See find_lights with source 'own'");
    let same = |n: &str| n.eq_ignore_ascii_case(name);
    let (mut presets, mut favorites, mut drawings) = (Vec::new(), Vec::new(), Vec::new());
    match kind {
        "own" => presets.push(cfg.user_presets.iter().find(|p| same(&p.name)).with_context(missing)?.clone()),
        "fav" => favorites.push(cfg.light_favorites.iter().find(|p| same(&p.name)).with_context(missing)?.clone()),
        _ => drawings.push(cfg.drawings.iter().find(|d| d.id.to_string() == name).with_context(missing)?.clone()),
    }
    // Tekeningen waar de lagen naar verwijzen gaan mee.
    let used = presets.iter().map(|p| &p.fx).chain(favorites.iter().flat_map(|f| &f.layers)).filter(|f| f.shape == Shape::Drawing).map(|f| f.drawing);
    for id in used.collect::<std::collections::BTreeSet<_>>() {
        drawings.extend(cfg.drawings.iter().find(|d| d.id == id).cloned());
    }
    Ok(Gift::Light { presets, favorites, drawings })
}

// ---------- kant van de gebruiker ----------

/// De map van de AI bij de gegevens van de gebruiker (`None` in het venster van de AI zelf).
pub fn ai_dir() -> Option<PathBuf> {
    util::ai_home().is_none().then(|| env::beside(&util::data_dir()))
}

/// Wat er klaarstaat, nieuwste eerst.
pub fn waiting(ai: &Path) -> Vec<(PathBuf, Gift)> {
    env::files_in(&ai.join(EXPORT)).into_iter().filter(|p| p.extension().is_some_and(|e| e == EXT)).filter_map(|p| Some((p.clone(), util::load_json(&p)?))).collect()
}

/// Uit de lijst: overgenomen of niet gewenst.
pub fn done(file: &Path) -> std::io::Result<()> {
    let dir = file.with_file_name(DONE);
    std::fs::create_dir_all(&dir)?;
    std::fs::rename(file, dir.join(file.file_name().unwrap_or_default()))
}

/// Wat er na het overnemen nog te doen is.
pub enum Taken {
    Lights,
    /// Bij de covers van dit liedje zetten.
    Cover {
        key: String,
        name: String,
        map: Box<SongMap>,
    },
    Session,
    Board,
}

/// Overnemen in de gegevens van de gebruiker. Er komt alleen iets bij: alles krijgt een nieuw
/// nummer en een vrije naam, dus er wordt nooit iets overschreven.
pub fn take(gift: Gift, ai: &Path, cfg: &mut Config) -> anyhow::Result<Taken> {
    Ok(match gift {
        Gift::Light { presets, favorites, drawings } => {
            let mut fresh = Vec::new();
            for mut d in drawings {
                ensure!(d.has_light() && d.frames.iter().all(|f| f.cells.len() == 64), "deze tekening klopt niet");
                let old = std::mem::replace(&mut d.id, Drawing::new("").id);
                fresh.push((old, d.id));
                crate::lights::drawing::register(&d);
                cfg.drawings.push(d);
            }
            let fix = |f: LightFx| {
                let mut f = tidy(f);
                if let Some(x) = fresh.iter().find(|x| x.0 == f.drawing).filter(|_| f.shape == Shape::Drawing) {
                    f.drawing = x.1;
                }
                f
            };
            let taken: Vec<String> = cfg.user_presets.iter().map(|p| p.name.clone()).chain(cfg.light_favorites.iter().map(|f| f.name.clone())).collect();
            let free = |n: &str| crate::config::free_name(n, taken.iter().map(String::as_str));
            cfg.user_presets.extend(presets.into_iter().map(|p| UserPreset { name: free(&p.name), fx: fix(p.fx) }));
            cfg.light_favorites.extend(favorites.into_iter().map(|f| LightFavorite { name: free(&f.name), layers: f.layers.into_iter().map(fix).collect(), order: f.order }));
            Taken::Lights
        }
        Gift::Cover { key, name, mut map, .. } => {
            ensure!(key.len() == 16 && key.chars().all(|c| c.is_ascii_hexdigit()), "deze cover klopt niet");
            let _ = map.sanitize();
            ensure!(!map.slices.is_empty() && !map.groups.is_empty(), "deze cover is leeg");
            crate::lights::drawing::register_all(&map.drawings);
            Taken::Cover { key, name, map }
        }
        Gift::Session(mut s) => {
            s.id = mix::new_id();
            s.modified = mix::now_secs();
            for x in s.sources_mut() {
                bring(x, ai)?;
            }
            mix::save(&s)?;
            Taken::Session
        }
        Gift::Board(mut b) => {
            b.id = mix::new_id();
            b.modified = mix::now_secs();
            for p in &mut b.pads {
                bring(&mut p.source, ai)?;
            }
            samples::save(&b)?;
            Taken::Board
        }
    })
}

/// Geluid dat alleen in de map van de AI staat, meenemen.
fn bring(s: &mut Source, ai: &Path) -> anyhow::Result<()> {
    let Source::File { path } = s else { return Ok(()) };
    ensure!(!super::friendly::elsewhere(&path.to_string_lossy()), "het geluid staat op een andere computer");
    if path.starts_with(ai) {
        let dir = mix::takes_dir();
        std::fs::create_dir_all(&dir)?;
        let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "wav".into());
        let to = dir.join(format!("ai-{}.{ext}", mix::new_id()));
        std::fs::copy(&*path, &to).context("het geluid van de AI is er niet meer")?;
        *path = to;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Rgb;
    use crate::lights::LayerOrder;

    #[test]
    fn taking_over_lights_only_adds() {
        let mut d = Drawing::new("tekening");
        d.frames[0].set(1, 1, Rgb::WHITE);
        let mine = UserPreset { name: "Golf".into(), fx: LightFx::new(Shape::Ripple, Rgb::CYAN) };
        let mut cfg = Config { user_presets: vec![mine.clone()], drawings: vec![d.clone()], ..Default::default() };
        let gift = Gift::Light {
            presets: vec![UserPreset { name: "Golf".into(), fx: LightFx { speed: 99.0, ..LightFx::drawn(d.id) } }],
            favorites: vec![LightFavorite { name: "Samen".into(), layers: vec![LightFx::drawn(d.id)], order: LayerOrder::Together }],
            drawings: vec![d.clone()],
        };
        take(gift, Path::new("x-ai"), &mut cfg).unwrap();
        assert_eq!((cfg.user_presets[0].clone(), cfg.drawings[0].clone()), (mine, d.clone()));
        assert_ne!(cfg.user_presets[1].name, "Golf");
        let new = cfg.drawings[1].id;
        assert!(new != d.id && cfg.user_presets[1].fx.drawing == new && cfg.light_favorites[0].layers[0].drawing == new);
        assert_eq!(cfg.user_presets[1].fx.speed, 4.0);
    }

    #[test]
    fn a_cover_with_a_strange_key_is_refused() {
        let g = Gift::Cover {
            key: "../../config".into(),
            song: String::new(),
            name: String::new(),
            map: Box::new(serde_json::from_str(r#"{"version":3,"difficulty":"Easy","slices":[],"groups":[],"pages":1,"edited":true,"label_colors":[]}"#).unwrap()),
        };
        assert!(take(g, Path::new("x-ai"), &mut Config::default()).is_err());
    }
}
