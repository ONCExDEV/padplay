//! Alleen voor de ontwikkelaar (`--features tour`): de app van buitenaf bedienen en schermbeelden
//! maken, om de interface te controleren. Leest opdrachten uit `cmd.txt` in `PADPLAY_TOUR_DIR` en
//! schrijft `done.txt` als ze klaar zijn. Zit niet in de uitgave.

use super::App;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct Tour {
    dir: Option<PathBuf>,
    cmds: VecDeque<String>,
    wait: u32,
    pos: Pos2,
    /// Er wordt nog een schermbeeld gemaakt.
    shot: Arc<AtomicBool>,
    busy: bool,
    /// Wachten tot dit moment (`sleep SECONDEN`, voor alles wat op de klok loopt).
    until: Option<std::time::Instant>,
    /// Nagespeelde drukken op de Launchpad.
    pub pads: Vec<crate::device::PadEvent>,
}

impl Tour {
    pub fn new() -> Self {
        Self { dir: std::env::var_os("PADPLAY_TOUR_DIR").map(PathBuf::from), ..Default::default() }
    }

    pub fn hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(dir) = self.dir.clone() else { return };
        ctx.request_repaint();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        // De echte muis en toetsen tellen niet mee, zodat een proefrit altijd hetzelfde doet.
        raw.events.clear();
        raw.focused = true;
        if self.shot.load(Ordering::Relaxed) {
            return;
        }
        if self.until.is_some_and(|t| std::time::Instant::now() < t) {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        if self.cmds.is_empty() {
            if self.busy {
                self.busy = false;
                let _ = std::fs::write(dir.join("done.txt"), "ok");
            }
            let f = dir.join("cmd.txt");
            if let Ok(t) = std::fs::read_to_string(&f) {
                let _ = std::fs::remove_file(&f);
                self.cmds = t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
                self.busy = true;
            }
            return;
        }
        let Some(line) = self.cmds.pop_front() else { return };
        let (cmd, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let nums: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let at = |i: usize| pos2(nums.get(i).copied().unwrap_or(0.0), nums.get(i + 1).copied().unwrap_or(0.0));
        let button = |raw: &mut egui::RawInput, pos: Pos2, button: PointerButton, pressed: bool| raw.events.push(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        match cmd {
            "size" => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(at(0).x, at(0).y))),
            "sleep" => self.until = Some(std::time::Instant::now() + std::time::Duration::from_secs_f32(nums.first().copied().unwrap_or(1.0).clamp(0.0, 30.0))),
            "wait" => self.wait = nums.first().copied().unwrap_or(10.0) as u32,
            "move" => {
                self.pos = at(0);
                raw.events.push(Event::PointerMoved(self.pos));
            }
            "down" => button(raw, self.pos, PointerButton::Primary, true),
            "up" => button(raw, self.pos, PointerButton::Primary, false),
            "click" | "rclick" | "dclick" | "cclick" => {
                let kind = match cmd {
                    "rclick" => "r",
                    "cclick" => "c",
                    _ => "",
                };
                let p = at(0);
                let one = [format!("move {} {}", p.x, p.y), "wait 1".into(), format!("{kind}press"), format!("{kind}release")];
                let mut steps = one.to_vec();
                if cmd == "dclick" {
                    steps.extend(["press".into(), "release".into()]);
                }
                for s in steps.into_iter().rev() {
                    self.cmds.push_front(s);
                }
            }
            "press" => button(raw, self.pos, PointerButton::Primary, true),
            "release" => button(raw, self.pos, PointerButton::Primary, false),
            "rpress" => button(raw, self.pos, PointerButton::Secondary, true),
            "rrelease" => button(raw, self.pos, PointerButton::Secondary, false),
            "cnone" => raw.events.push(Event::ModifiersChanged(Modifiers::NONE)),
            "cpress" => {
                raw.events.extend([Event::ModifiersChanged(Modifiers::COMMAND), Event::PointerButton { pos: self.pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::COMMAND }])
            }
            "crelease" => raw.events.push(Event::PointerButton { pos: self.pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::COMMAND }),
            "scroll" => raw.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, nums.first().copied().unwrap_or(0.0)),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            }),
            "text" => raw.events.push(Event::Text(rest.to_string())),
            "key" => {
                let mut modifiers = Modifiers::NONE;
                let mut name = rest;
                while let Some((m, k)) = name.split_once('+') {
                    match m {
                        "Ctrl" => modifiers = modifiers.plus(Modifiers { ctrl: true, command: true, ..Modifiers::NONE }),
                        "Shift" => modifiers = modifiers.plus(Modifiers::SHIFT),
                        _ => {}
                    }
                    name = k;
                }
                if let Some(key) = Key::from_name(name) {
                    for pressed in [true, false] {
                        raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                    }
                }
            }
            // lp KOLOM RIJ (van boven, 0..8), of `lp top K` / `lp right K`; `lpup` laat los.
            "lp" | "lpup" => {
                let w: Vec<&str> = rest.split_whitespace().collect();
                let n = |i: usize| w.get(i).and_then(|x| x.parse::<u8>().ok()).unwrap_or(0).min(7);
                let pad = match w.first() {
                    Some(&"top") => crate::device::Pad::top(n(1)),
                    Some(&"right") => crate::device::Pad::right(n(1)),
                    _ => crate::device::Pad::grid(n(0), n(1)),
                };
                self.pads.push(crate::device::PadEvent { pad, pressed: cmd == "lp", velocity: 110 });
            }
            "shot" => {
                self.shot.store(true, Ordering::Relaxed);
                let (file, shot) = (dir.join(format!("{rest}.png")), self.shot.clone());
                ctx.request_screenshot(move |image| {
                    let [w, h] = image.resolution();
                    let rgba: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let _ = image::save_buffer(file, &rgba, w as u32, h as u32, image::ColorType::Rgba8);
                    shot.store(false, Ordering::Relaxed);
                });
            }
            "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => eprintln!("tour: onbekend '{line}'"),
        }
    }
}

impl App {
    /// Beeld van de Launchpad als tekst (proefrit).
    pub(super) fn tour_frame(&self) {
        let Some(dir) = &self.tour.dir else { return };
        let mut s = String::new();
        for row in 0..8u8 {
            for col in 0..8u8 {
                let c = self.device_frame.get(crate::device::Pad::grid(col, row));
                s += &format!("{:02x}{:02x}{:02x} ", c.r, c.g, c.b);
            }
            s.push('\n');
        }
        let _ = std::fs::write(dir.join("frame.txt"), s);
    }
}
