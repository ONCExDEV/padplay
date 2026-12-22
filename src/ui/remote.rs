//! Het venster van de AI (`--ai-window`): dezelfde app, maar bediend via standaard in- en uitvoer
//! door de MCP-server (zie `mcp::window`). Elke regel is een vraag met een paar stappen; daarna gaat
//! terug wat er op het scherm staat, als tekst met plekken en eventueel als plaatje.
//!
//! De echte muis en toetsen tellen hier niet mee, zodat de gebruiker en de AI elkaar niet storen.
//! Ook het klembord van de gebruiker blijft met rust.

use super::dialog;
use super::theme::icon;
use crate::device::{Frame, Pad, PadEvent};
use crossbeam_channel::{Receiver, TryRecvError, bounded};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ARG: &str = "--ai-window";
pub const SOUND: &str = "--sound";
/// Afsluitcode: er staat al een venster van de AI open.
pub const BUSY: i32 = 3;

static SOUND_ON: AtomicBool = AtomicBool::new(false);

pub fn set_sound(on: bool) {
    SOUND_ON.store(on, Ordering::Relaxed);
}

/// Het venster van de AI maakt geen geluid, tenzij de gebruiker dat vroeg.
pub fn silent() -> bool {
    crate::util::ai_home().is_some() && !SOUND_ON.load(Ordering::Relaxed)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// Wat er na elkaar gebeurt.
    pub steps: Vec<Step>,
    /// Schermbeeld hierheen (PNG, één beeldpunt per punt op het scherm).
    pub picture: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Move {
        x: f32,
        y: f32,
    },
    Button {
        right: bool,
        down: bool,
        ctrl: bool,
    },
    /// Beelden overslaan, zodat de app kan reageren.
    Wait {
        frames: u32,
    },
    Sleep {
        secs: f32,
    },
    Scroll {
        by: f32,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
    },
    /// Een knop op de nagebootste Launchpad.
    Pad {
        pad: Pad,
        down: bool,
    },
    Size {
        w: f32,
        h: f32,
    },
    /// Bestanden voor de volgende keer dat de app om een bestand vraagt.
    Files {
        files: Vec<PathBuf>,
    },
    Close,
}

/// Een stukje tekst op het scherm, met het midden ervan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub text: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub size: [f32; 2],
    pub seen: Vec<Seen>,
    /// De nagebootste Launchpad (100 kleuren, zie `Pad::index`).
    pub pads: Vec<[u8; 3]>,
    /// Er werd om een bestand gevraagd.
    pub dialog: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Screen {
    /// Bij de eerstvolgende tekening opschrijven wat er staat.
    wanted: bool,
    seen: Option<Vec<Seen>>,
}

pub struct Remote {
    asks: Receiver<Ask>,
    steps: VecDeque<Step>,
    picture: Option<PathBuf>,
    /// Er is een vraag bezig.
    busy: bool,
    error: Option<String>,
    skip: u32,
    until: Option<Instant>,
    pos: Pos2,
    shot: Option<Arc<AtomicBool>>,
    screen: Arc<Mutex<Screen>>,
    /// Nagespeelde drukken op de Launchpad.
    pub pads: Vec<PadEvent>,
}

/// Kijkt mee met wat de app tekent, en houdt het klembord van de gebruiker erbuiten.
struct Watch(Arc<Mutex<Screen>>);

impl egui::Plugin for Watch {
    fn debug_name(&self) -> &'static str {
        "ai-window"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, out: &mut egui::FullOutput) {
        out.platform_output.commands.clear();
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.wanted {
            s.wanted = false;
            s.seen = Some(read_shapes(&out.shapes));
        }
    }
}

/// De gewone app bedienen om schermen te bekijken (docs/TESTING.md); zit niet in een uitgave.
fn for_tests() -> bool {
    cfg!(debug_assertions) && std::env::var_os("PADPLAY_REMOTE").is_some()
}

impl Remote {
    /// Alleen in het venster van de AI.
    pub fn start(ctx: &egui::Context) -> Option<Self> {
        if crate::util::ai_home().is_none() && !for_tests() {
            return None;
        }
        let (tx, asks) = bounded(16);
        let wake = ctx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if let Ok(a) = serde_json::from_str(&line)
                    && tx.send(a).is_err()
                {
                    return;
                }
                wake.request_repaint();
            }
            // De server is weg: dan dit venster ook.
            drop(tx);
            wake.request_repaint();
        });
        let screen = Arc::new(Mutex::new(Screen::default()));
        ctx.add_plugin(Watch(screen.clone()));
        Some(Self { asks, steps: VecDeque::new(), picture: None, busy: false, error: None, skip: 0, until: None, pos: Pos2::ZERO, shot: None, screen, pads: Vec::new() })
    }

    pub fn hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, launchpad: &Frame) {
        ctx.request_repaint();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        raw.events.clear();
        raw.dropped_files.clear();
        raw.hovered_files.clear();
        raw.focused = true;
        if self.until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if !self.busy {
            match self.asks.try_recv() {
                Ok(a) => {
                    self.steps = a.steps.into();
                    self.picture = a.picture;
                    self.error = None;
                    self.busy = true;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
        if let Some(s) = self.steps.pop_front() {
            self.step(ctx, raw, s);
            // Na elke stap een beeld ertussen, net als bij een echte hand.
            self.skip = self.skip.max(1);
            return;
        }
        // Alles gedaan: eerst het schermbeeld, dan de tekst.
        if let Some(to) = self.picture.take() {
            let done = Arc::new(AtomicBool::new(false));
            self.shot = Some(done.clone());
            let ppp = ctx.pixels_per_point();
            ctx.request_screenshot(move |image| {
                let [w, h] = image.resolution();
                let rgb: Vec<u8> = image.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
                if let Some(full) = image::RgbImage::from_raw(w as u32, h as u32, rgb) {
                    let (w, h) = ((w as f32 / ppp).round().max(1.0) as u32, (h as f32 / ppp).round().max(1.0) as u32);
                    let _ = image::imageops::resize(&full, w, h, image::imageops::FilterType::Triangle).save(to);
                }
                done.store(true, Ordering::Relaxed);
            });
            return;
        }
        if self.shot.as_ref().is_some_and(|s| !s.load(Ordering::Relaxed)) {
            return;
        }
        self.shot = None;
        let mut screen = self.screen.lock().unwrap_or_else(|e| e.into_inner());
        let Some(seen) = screen.seen.take() else {
            screen.wanted = true;
            return;
        };
        let size = ctx.content_rect().size();
        let pads = launchpad.0.iter().map(|c| [c.r, c.g, c.b]).collect();
        let a = Answer { size: [size.x, size.y], seen, pads, dialog: dialog::take_asked(), error: self.error.take() };
        self.busy = false;
        let mut out = std::io::stdout().lock();
        let _ = serde_json::to_string(&a).map(|t| writeln!(out, "{t}").and_then(|_| out.flush()));
    }

    fn step(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, s: Step) {
        match s {
            Step::Move { x, y } => {
                self.pos = pos2(x, y);
                raw.events.push(Event::PointerMoved(self.pos));
            }
            Step::Button { right, down, ctrl } => {
                let modifiers = if ctrl { Modifiers::COMMAND } else { Modifiers::NONE };
                raw.events.push(Event::ModifiersChanged(modifiers));
                raw.events.push(Event::PointerButton { pos: self.pos, button: if right { PointerButton::Secondary } else { PointerButton::Primary }, pressed: down, modifiers });
                if !down {
                    raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
                }
            }
            Step::Wait { frames } => self.skip = frames.min(600),
            Step::Sleep { secs } => self.until = Some(Instant::now() + Duration::from_secs_f32(secs.clamp(0.0, 60.0))),
            Step::Scroll { by } => raw.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            }),
            Step::Text { text } => raw.events.push(Event::Text(text)),
            Step::Key { key } => match parse_key(&key) {
                Some((key, modifiers)) => {
                    raw.events.push(Event::ModifiersChanged(modifiers));
                    for pressed in [true, false] {
                        raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                    }
                    raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
                }
                None => self.error = Some(format!("unknown key '{key}'")),
            },
            Step::Pad { pad, down } => self.pads.push(PadEvent { pad, pressed: down, velocity: if down { 110 } else { 0 } }),
            Step::Size { w, h } => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w.clamp(900.0, 2560.0), h.clamp(620.0, 1440.0)))),
            Step::Files { files } => dialog::prepare(files),
            Step::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }
}

/// "Ctrl+Shift+Z", "Enter", "ArrowLeft" …
pub fn parse_key(text: &str) -> Option<(Key, Modifiers)> {
    let mut m = Modifiers::NONE;
    let mut name = text.trim();
    while let Some((a, rest)) = name.split_once('+').filter(|(_, r)| !r.is_empty()) {
        m = m.plus(match a.trim().to_lowercase().as_str() {
            "ctrl" | "control" | "cmd" => Modifiers { ctrl: true, command: true, ..Modifiers::NONE },
            "shift" => Modifiers::SHIFT,
            "alt" => Modifiers::ALT,
            _ => return None,
        });
        name = rest.trim();
    }
    let key = match name.to_lowercase().as_str() {
        "esc" => Key::Escape,
        "left" | "arrowleft" => Key::ArrowLeft,
        "right" | "arrowright" => Key::ArrowRight,
        "up" | "arrowup" => Key::ArrowUp,
        "down" | "arrowdown" => Key::ArrowDown,
        "del" => Key::Delete,
        "return" => Key::Enter,
        lower => Key::from_name(name).or_else(|| Key::from_name(&name.to_uppercase())).or_else(|| Key::ALL.iter().copied().find(|k| k.name().to_lowercase() == lower))?,
    };
    Some((key, m))
}

/// Alle tekst die echt te zien is. Wat onder een later getekend vlak ligt (een menu of venster
/// eroverheen) telt niet mee.
fn read_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<Seen> {
    fn add(s: &Shape, clip: Rect, out: &mut Vec<(Seen, Rect)>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| add(s, clip, out)),
            Shape::Rect(r) if r.fill.a() == 255 => {
                let cover = r.rect.intersect(clip);
                if cover.is_positive() {
                    out.retain(|(_, at)| !cover.contains(at.center()));
                }
            }
            Shape::Text(t) if t.opacity_factor > 0.05 => {
                let at = t.visual_bounding_rect().intersect(clip);
                let text = readable(t.galley.text());
                if at.is_positive() && !text.is_empty() {
                    let c = at.center();
                    out.push((Seen { text, x: c.x.round(), y: c.y.round() }, at));
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        add(&s.shape, s.clip_rect, &mut out);
    }
    // Van boven naar beneden, en op één regel van links naar rechts.
    out.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut row = 0.0;
    let mut n = 0;
    let mut keyed: Vec<(i32, Seen)> = Vec::with_capacity(out.len());
    for (s, _) in out {
        if s.y - row > 8.0 {
            n += 1;
            row = s.y;
        }
        keyed.push((n, s));
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.x.total_cmp(&b.1.x)));
    keyed.into_iter().map(|x| x.1).collect()
}

/// Tekst zoals een mens hem leest: pictogrammen als woord tussen haken.
fn readable(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\u{E000}'..='\u{F8FF}' => {
                out.push('[');
                out.push_str(icon_name(c));
                out.push_str("] ");
            }
            '\n' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn icon_name(c: char) -> &'static str {
    const NAMES: &[(&str, &str)] = &[
        (icon::PLAY, "play"),
        (icon::PAUSE, "pause"),
        (icon::STOP, "stop"),
        (icon::PREV, "previous"),
        (icon::BACK, "back"),
        (icon::NEXT, "next"),
        (icon::RESTART, "restart"),
        (icon::SETTINGS, "settings"),
        (icon::LIBRARY, "library"),
        (icon::STUDIO, "studio"),
        (icon::MUSIC, "music"),
        (icon::ADD, "add"),
        (icon::DELETE, "delete"),
        (icon::FOLDER, "folder"),
        (icon::SEARCH, "search"),
        (icon::LAYERS, "layers"),
        (icon::CUT, "split"),
        (icon::VOLUME, "volume"),
        (icon::BRIGHTNESS, "light"),
        (icon::MUTE, "muted"),
        (icon::CHECK, "check"),
        (icon::CLOSE, "close"),
        (icon::INFO, "info"),
        (icon::WARNING, "warning"),
        (icon::SAVE, "save"),
        (icon::KEYBOARD, "keyboard"),
        (icon::UNDO, "undo"),
        (icon::REDO, "redo"),
        (icon::EYE, "view"),
        (icon::GRID, "grid"),
        (icon::SPEAKER, "sound"),
        (icon::SYNC, "refresh"),
        (icon::SLIDERS, "sliders"),
        (icon::HEART, "favorite"),
        (icon::HEART_FILL, "favorite on"),
        (icon::STAR, "star"),
        (icon::RECORD, "record"),
        (icon::LOOP, "loop"),
        (icon::DRUM, "drums"),
        (icon::EXPORT, "export"),
        (icon::IMPORT, "import"),
        (icon::EDIT, "edit"),
        (icon::COPY, "copy"),
        (icon::PASTE, "paste"),
        (icon::PALETTE, "colors"),
        (icon::CHEVRON_DOWN, "unfold"),
        (icon::CHEVRON_LEFT, "earlier"),
        (icon::CHEVRON_RIGHT, "folded"),
        (icon::LIST, "list"),
        (icon::MORE, "more"),
        (icon::HISTORY, "history"),
    ];
    NAMES.iter().find(|(g, _)| g.starts_with(c)).map_or("icon", |x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_understood_the_way_people_write_them() {
        assert_eq!(parse_key("Enter").unwrap().0, Key::Enter);
        let (k, m) = parse_key("ctrl+shift+z").unwrap();
        assert!(k == Key::Z && m.ctrl && m.command && m.shift);
        assert_eq!(parse_key("F2").unwrap().0, Key::F2);
        assert_eq!(parse_key("left").unwrap().0, Key::ArrowLeft);
        assert!(parse_key("foo+a").is_none() && parse_key("onzin").is_none());
    }

    #[test]
    fn text_under_a_menu_is_not_seen_and_icons_have_names() {
        let ctx = egui::Context::default();
        let run = || {
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() }, |ui| {
                let p = ui.painter();
                let font = egui::FontId::proportional(14.0);
                p.text(pos2(20.0, 20.0), egui::Align2::LEFT_CENTER, "onder", font.clone(), egui::Color32::WHITE);
                p.rect_filled(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 60.0)), 0.0, egui::Color32::BLACK);
                p.text(pos2(120.0, 41.0), egui::Align2::LEFT_CENTER, "rechts", font.clone(), egui::Color32::WHITE);
                p.text(pos2(20.0, 40.0), egui::Align2::LEFT_CENTER, format!("{} Nieuw", icon::ADD), font, egui::Color32::WHITE);
            })
        };
        run().textures_delta.clear();
        let mut out = run();
        out.textures_delta.clear();
        let seen: Vec<String> = read_shapes(&out.shapes).into_iter().map(|s| s.text).collect();
        assert_eq!(seen, ["[add] Nieuw", "rechts"]);
    }
}
