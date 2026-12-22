//! Het venster van de AI openen, bekijken en bedienen (de andere kant van `ui::remote`).

use super::friendly::parse_pad;
use super::lights;
use super::tools::{Args, Out, State};
use crate::device::{Frame, Pad, Rgb};
use crate::ui::remote::{self, Answer, Ask, Seen, Step};
use anyhow::{Context, bail, ensure};
use crossbeam_channel::{Receiver, RecvTimeoutError, unbounded};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Window {
    child: Child,
    to: ChildStdin,
    from: Receiver<Answer>,
}

/// Houdt een venster van een andere server deze map bezet?
pub fn someone_else_has_it() -> bool {
    let p = crate::util::data_dir().join("padplay.lock");
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(p).is_ok_and(|f| f.try_lock().is_err())
}

impl Window {
    fn ask(&mut self, steps: Vec<Step>, picture: Option<PathBuf>) -> anyhow::Result<Answer> {
        let slept: f32 = steps.iter().map(|s| if let Step::Sleep { secs } = s { *secs } else { 0.0 }).sum();
        let line = serde_json::to_string(&Ask { steps, picture })?;
        let sent = writeln!(self.to, "{line}").and_then(|_| self.to.flush());
        match sent.map(|_| self.from.recv_timeout(Duration::from_secs_f32(45.0 + slept))) {
            Ok(Ok(a)) => Ok(a),
            Ok(Err(RecvTimeoutError::Timeout)) => bail!("the window does not answer. Close it with window_close and open it again"),
            _ => {
                let code = self.child.wait().ok().and_then(|s| s.code());
                ensure!(code != Some(remote::BUSY), "another AI chat already has the PadPlay AI window open");
                bail!("the window has stopped (code {}). Open it again with window_open", code.map_or("unknown".into(), |c| c.to_string()))
            }
        }
    }
}

/// Netjes sluiten, zodat alles bewaard wordt. `false` = er was geen venster.
pub fn close(st: &State) -> bool {
    let Some(mut w) = st.window.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
    let running = matches!(w.child.try_wait(), Ok(None));
    if running {
        let _ = serde_json::to_string(&Ask { steps: vec![Step::Close], picture: None }).map(|l| writeln!(w.to, "{l}").and_then(|_| w.to.flush()));
        let until = Instant::now() + Duration::from_secs(8);
        while matches!(w.child.try_wait(), Ok(None)) {
            if Instant::now() > until {
                let _ = w.child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    let _ = w.child.wait();
    running
}

pub fn open(st: &State, a: &Args) -> anyhow::Result<Out> {
    let mut slot = st.window.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = slot.as_mut() {
        if matches!(w.child.try_wait(), Ok(None)) {
            return report(st, a, w, Vec::new(), "The window was already open.");
        }
        *slot = None;
    }
    ensure!(!someone_else_has_it(), "another AI chat already has the PadPlay AI window open");
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg(remote::ARG);
    if a.flag("sound", false) {
        cmd.arg(remote::SOUND);
    }
    let mut child = cmd.env("PADPLAY_DATA_DIR", &st.env.user).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("the window could not be started")?;
    let (Some(to), Some(out)) = (child.stdin.take(), child.stdout.take()) else { bail!("the window could not be started") };
    let (tx, from) = unbounded();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(a) = serde_json::from_str(&l)
                && tx.send(a).is_err()
            {
                return;
            }
        }
    });
    let w = slot.insert(Window { child, to, from });
    let size = Step::Size { w: a.number("width").unwrap_or(1280.0) as f32, h: a.number("height").unwrap_or(820.0) as f32 };
    let r = report(st, a, w, vec![size, Step::Wait { frames: 30 }, Step::Sleep { secs: 0.6 }], "The window is open.");
    if r.is_err() {
        let _ = w.child.kill();
        let _ = w.child.wait();
        *slot = None;
    }
    r
}

fn with(st: &State, f: impl FnOnce(&mut Window) -> anyhow::Result<Out>) -> anyhow::Result<Out> {
    let mut slot = st.window.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(slot.as_mut().context("the window is not open. Use window_open first")?);
    if slot.as_mut().is_some_and(|w| !matches!(w.child.try_wait(), Ok(None))) {
        *slot = None;
    }
    r
}

pub fn look(st: &State, a: &Args) -> anyhow::Result<Out> {
    with(st, |w| report(st, a, w, Vec::new(), "This is on the screen now."))
}

/// Iets doen en vertellen wat er daarna op het scherm staat.
fn report(st: &State, a: &Args, w: &mut Window, steps: Vec<Step>, head: &str) -> anyhow::Result<Out> {
    let shot = (st.pictures && a.flag("picture", true)).then(|| st.env.root.join("scherm.png"));
    let r = w.ask(steps, shot.clone())?;
    let mut out = Out::text(format!("{head} Size {:.0}x{:.0}.\n{}", r.size[0], r.size[1], screen_text(&r.seen)));
    let mut f = Frame::default();
    for (to, c) in f.0.iter_mut().zip(&r.pads) {
        *to = Rgb::new(c[0], c[1], c[2]);
    }
    let lit = f.0.iter().filter(|c| !c.is_off()).count();
    if lit > 0 {
        out.text += &format!("\nSimulated Launchpad ({lit} lamps on):\n{}", lights::letters(&[(0.0, &f)]).split_once('\n').map_or("", |x| x.1).trim_end());
    }
    for t in [r.dialog, r.error].into_iter().flatten() {
        out.text += &format!("\n{t}");
    }
    if let Some(p) = shot {
        if let Ok(b) = std::fs::read(&p) {
            out.pictures.push(b);
        }
        let _ = std::fs::remove_file(p);
    }
    Ok(out)
}

/// De tekst op het scherm, een regel per rij, met het midden van elk stukje erachter.
fn screen_text(seen: &[Seen]) -> String {
    const MOST: usize = 260;
    let mut out = String::new();
    let mut row = f32::MIN;
    for s in seen.iter().take(MOST) {
        if (s.y - row).abs() > 8.0 {
            row = s.y;
            out.push('\n');
        } else {
            out += " | ";
        }
        let text: String = s.text.chars().take(120).collect();
        out += &format!("{text} ({:.0},{:.0})", s.x, s.y);
    }
    if seen.len() > MOST {
        out += &format!("\n… {} more pieces of text", seen.len() - MOST);
    }
    if out.is_empty() { "There is no text on the screen.".into() } else { out.trim_start().to_string() }
}

/// Waar een tekst op het scherm staat: precies zo, zo begint hij, of hij komt erin voor.
fn place(seen: &[Seen], text: &str, nth: Option<usize>) -> anyhow::Result<(f32, f32)> {
    let want = text.trim().to_lowercase();
    ensure!(!want.is_empty(), "click needs a text or a position");
    // Pictogrammen mogen genoemd worden, maar het hoeft niet: "[play] Speel" is ook "Speel".
    let plain = |s: &str| {
        let mut t = s.to_lowercase();
        while let Some((a, b)) = t.clone().split_once('[').and_then(|(a, r)| r.split_once(']').map(|(_, b)| (a.to_string(), b.to_string()))) {
            t = a + &b;
        }
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    type Test<'a> = Box<dyn Fn(&Seen) -> bool + 'a>;
    let tests: [Test; 3] =
        [Box::new(|s| s.text.to_lowercase() == want || plain(&s.text) == want), Box::new(|s| plain(&s.text).starts_with(&want)), Box::new(|s| s.text.to_lowercase().contains(&want))];
    for test in &tests {
        let hits: Vec<&Seen> = seen.iter().filter(|s| test(s)).collect();
        match (hits.len(), nth) {
            (0, _) => {}
            (1, None | Some(1)) => return Ok((hits[0].x, hits[0].y)),
            (n, Some(k)) => return hits.get(k.wrapping_sub(1)).map(|s| (s.x, s.y)).with_context(|| format!("'{text}' is there {n} times, not {k}")),
            (n, None) => bail!(
                "'{text}' is on the screen {n} times: {}. Add \"nth\" or click on a position",
                hits.iter().take(8).enumerate().map(|(i, s)| format!("{} = '{}' ({:.0},{:.0})", i + 1, s.text, s.x, s.y)).collect::<Vec<_>>().join(", ")
            ),
        }
    }
    bail!("'{text}' is not on the screen. Use window_look to see what is there; scroll if it may be further down")
}

fn point(v: &Value) -> Option<(f32, f32)> {
    let l = v.as_array().filter(|l| l.len() == 2)?;
    Some((l[0].as_f64()? as f32, l[1].as_f64()? as f32))
}

pub fn act(st: &State, a: &Args) -> anyhow::Result<Out> {
    let steps = a.list("steps");
    ensure!((1..=60).contains(&steps.len()), "give 1 to 60 steps");
    with(st, |w| {
        for (i, s) in steps.iter().enumerate() {
            let done = one(w, s).with_context(|| format!("step {} did not work ({} before it did)", i + 1, i));
            if let Err(e) = done {
                // Meteen laten zien hoe het scherm er dan bij staat: dat scheelt een ronde.
                return Ok(match report(st, a, w, Vec::new(), "The screen is now:") {
                    Ok(mut o) => {
                        o.text = format!("Error: {e:#}\n{}", o.text);
                        o
                    }
                    Err(_) => return Err(e),
                });
            }
        }
        report(st, a, w, vec![Step::Wait { frames: 12 }, Step::Sleep { secs: 0.25 }], &format!("Done, {} step(s).", steps.len()))
    })
}

/// Eén stap uitvoeren.
fn one(w: &mut Window, v: &Value) -> anyhow::Result<()> {
    let a = Args(v.clone());
    let kinds = ["click", "double_click", "right_click", "type", "key", "scroll", "drag", "pad", "files", "wait"];
    let kind = kinds.into_iter().find(|k| a.get(k).is_some()).with_context(|| format!("a step has one of: {}", kinds.join(", ")))?;
    let nth = a.number("nth").map(|n| n as usize);
    let at = |w: &mut Window, v: &Value| -> anyhow::Result<(f32, f32)> {
        match (point(v), v.as_str()) {
            (Some(p), _) => Ok(p),
            (None, Some(t)) => place(&w.ask(Vec::new(), None)?.seen, t, nth),
            _ => bail!("give a text like \"Speel\" or a position like [640,400]"),
        }
    };
    let press = |right| [Step::Button { right, down: true, ctrl: false }, Step::Button { right, down: false, ctrl: false }];
    let val = a.get(kind).context("step")?;
    let mut steps = Vec::new();
    match kind {
        "click" | "double_click" | "right_click" => {
            let (x, y) = at(w, val)?;
            // Eerst even erop staan: sommige knoppen verschijnen pas dan.
            steps.extend([Step::Move { x, y }, Step::Wait { frames: 3 }]);
            steps.extend(press(kind == "right_click"));
            if kind == "double_click" {
                steps.extend(press(false));
            }
        }
        "type" => steps.push(Step::Text { text: a.text("type").context("type needs a text")? }),
        "key" => {
            let key = a.text("key").context("key needs a name")?;
            ensure!(remote::parse_key(&key).is_some(), "unknown key '{key}'. Examples: Enter, Escape, Delete, F2, Ctrl+Z, ArrowLeft");
            steps.push(Step::Key { key });
        }
        "scroll" => {
            if let Some(p) = a.get("at") {
                let (x, y) = at(w, p)?;
                steps.push(Step::Move { x, y });
            }
            steps.push(Step::Scroll { by: a.number("scroll").context("scroll needs a number: negative = down")? as f32 });
        }
        "drag" => {
            let l = val.as_array().filter(|l| l.len() >= 2).context("drag needs two positions: [[100,200],[300,200]]")?;
            let points = l.iter().map(|p| at(w, p)).collect::<anyhow::Result<Vec<_>>>()?;
            let (x, y) = points[0];
            steps.extend([Step::Move { x, y }, Step::Wait { frames: 2 }, Step::Button { right: false, down: true, ctrl: false }]);
            for pair in points.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                steps.extend((1..=12).map(|k| f32::from(k as u8) / 12.0).map(|k| Step::Move { x: x0 + (x1 - x0) * k, y: y0 + (y1 - y0) * k }));
            }
            steps.push(Step::Button { right: false, down: false, ctrl: false });
        }
        "pad" => {
            let pads: Vec<Pad> = a.texts("pad").iter().map(|p| parse_pad(p)).collect::<Result<_, _>>()?;
            ensure!(!pads.is_empty(), "pad needs a pad like r1c1");
            let secs = a.number("seconds").unwrap_or(0.15).clamp(0.02, 30.0) as f32;
            steps.extend(pads.iter().map(|&pad| Step::Pad { pad, down: true }));
            steps.push(Step::Sleep { secs });
            steps.extend(pads.iter().map(|&pad| Step::Pad { pad, down: false }));
        }
        "files" => {
            let files = a.texts("files").iter().map(|f| super::friendly::local_file(f)).collect::<anyhow::Result<Vec<PathBuf>>>()?;
            steps.push(Step::Files { files });
        }
        _ => steps.push(Step::Sleep { secs: a.number("wait").unwrap_or(1.0).clamp(0.0, 30.0) as f32 }),
    }
    steps.push(Step::Wait { frames: 6 });
    let r = w.ask(steps, None)?;
    match r.error {
        Some(e) => bail!(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_found_the_way_a_person_would_mean_it() {
        let s = |t: &str, x: f32| Seen { text: t.into(), x, y: 10.0 };
        let seen = [s("[play] Speel", 1.0), s("Speelbaar", 2.0), s("Speel dit liedje", 3.0), s("Nieuw", 4.0), s("Nieuw", 5.0)];
        assert_eq!(place(&seen, "speel", None).unwrap().0, 1.0);
        assert_eq!(place(&seen, "[play]", None).unwrap().0, 1.0);
        assert_eq!(place(&seen, "Speelb", None).unwrap().0, 2.0);
        assert_eq!(place(&seen, "dit liedje", None).unwrap().0, 3.0);
        assert!(place(&seen, "Nieuw", None).unwrap_err().to_string().contains("2 times"));
        assert_eq!(place(&seen, "Nieuw", Some(2)).unwrap().0, 5.0);
        assert!(place(&seen, "Nieuw", Some(3)).is_err() && place(&seen, "weg", None).is_err());
        assert_eq!(screen_text(&seen[..2]), "[play] Speel (1,10) | Speelbaar (2,10)");
    }
}
