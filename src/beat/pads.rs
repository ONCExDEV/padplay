//! Beat maken op de Launchpad. Drie weergaven, te kiezen met de bovenrij:
//!
//! * **Stappen** – elke rij is een spoor, elke kolom een stap (1–8 of 9–16). Tik = aan/uit.
//! * **Drumpads** – bovenaan de patronen A–H en dempen per spoor, daaronder 8 grote pads om live
//!   te spelen (en op te nemen).
//! * **Toetsen** – een toetsenbord in de gekozen toonladder; elke rij ligt een kwart hoger.
//!
//! Bovenrij: start/stop · opnemen · stap 1–8 · stap 9–16 · stappen · drumpads · toetsen · metronoom.
//! Rechterkolom: dempen per spoor (bij Toetsen: spoor kiezen).

use super::{BeatProject, PATTERNS, STEPS, TRACKS};
use crate::device::{Frame, Pad, PadEvent, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PadView {
    #[default]
    Steps,
    Drums,
    Keys,
}

impl PadView {
    pub const ALL: [PadView; 3] = [PadView::Steps, PadView::Drums, PadView::Keys];

    pub fn name(self) -> &'static str {
        match self {
            PadView::Steps => "Stappen",
            PadView::Drums => "Drumpads",
            PadView::Keys => "Toetsen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadAction {
    TogglePlay,
    ToggleRecord,
    ToggleMetronome,
    ToggleStep { track: usize, step: usize },
    ToggleMute(usize),
    SelectPattern(usize),
    NoteOn { track: usize, note: u8, vel: f32 },
    NoteOff { track: usize, note: u8 },
}

/// Wat de Launchpad nodig heeft om te tekenen.
pub struct PadLook {
    pub now: f64,
    pub playing: bool,
    pub recording: bool,
    /// (patroon, stap) die nu klinkt.
    pub pos: Option<(usize, usize)>,
    /// Hoe fel elk spoor net klonk (0..1).
    pub flash: [f32; TRACKS],
}

pub const VIEW_COLOR: Rgb = Rgb::new(52, 211, 153);

pub struct BeatPads {
    pub view: PadView,
    /// Stap 1–8 (0) of 9–16 (1).
    pub half: usize,
    /// De helft volgt de afspeelpositie.
    pub follow: bool,
    /// Gekozen spoor (toetsenbord, instellingen op het scherm).
    pub track: usize,
    /// Ingedrukte speelpads: (pad, spoor, noot).
    held: Vec<(Pad, usize, u8)>,
}

impl Default for BeatPads {
    fn default() -> Self {
        Self { view: PadView::Steps, half: 0, follow: true, track: 0, held: Vec::new() }
    }
}

/// Drumpad-weergave: spoor van de 2×2-pad op (kolom, rij vanaf boven), rijen 4..8.
fn drum_track(col: u8, row: u8) -> Option<usize> {
    (row >= 4).then(|| (col / 2) as usize + ((row - 4) / 2) as usize * 4)
}

impl BeatPads {
    /// Noot onder een pad van het toetsenbord.
    pub fn key_note(proj: &BeatProject, track: usize, col: u8, row: u8) -> u8 {
        let Some(tr) = proj.tracks.get(track) else { return 60 };
        if tr.sound.is_drum() {
            return tr.pad_note(proj.root);
        }
        let from_bottom = 7 - row as usize;
        let degree = col as usize + from_bottom * proj.scale.row_step();
        proj.scale.note(tr.base_note(proj.root), degree)
    }

    /// Helft volgen tijdens het afspelen.
    pub fn follow_playhead(&mut self, pos: Option<(usize, usize)>) {
        if self.follow
            && let Some((_, step)) = pos
        {
            self.half = step / 8;
        }
    }

    /// Loslaten van alles (bv. bij wisselen van tabblad).
    pub fn release_all(&mut self) -> Vec<PadAction> {
        self.held.drain(..).map(|(_, track, note)| PadAction::NoteOff { track, note }).collect()
    }

    pub fn handle(&mut self, ev: PadEvent, proj: &BeatProject) -> Vec<PadAction> {
        if !ev.pressed {
            if let Some(i) = self.held.iter().position(|h| h.0 == ev.pad) {
                let (_, track, note) = self.held.remove(i);
                return vec![PadAction::NoteOff { track, note }];
            }
            return Vec::new();
        }
        let vel = (ev.velocity.max(1) as f32 / 127.0).clamp(0.05, 1.0);
        if let Some(i) = ev.pad.top_index() {
            return match i {
                0 => vec![PadAction::TogglePlay],
                1 => vec![PadAction::ToggleRecord],
                2 | 3 => {
                    let h = (i - 2) as usize;
                    // Nog een keer op de helft die al gekozen is: weer meelopen met het afspelen.
                    self.follow = self.half == h && !self.follow;
                    self.half = h;
                    Vec::new()
                }
                4 => {
                    self.view = PadView::Steps;
                    Vec::new()
                }
                5 => {
                    self.view = PadView::Drums;
                    Vec::new()
                }
                6 => {
                    self.view = PadView::Keys;
                    Vec::new()
                }
                _ => vec![PadAction::ToggleMetronome],
            };
        }
        if let Some(i) = ev.pad.right_index() {
            let t = i as usize;
            if self.view == PadView::Keys {
                self.track = t.min(TRACKS - 1);
                return Vec::new();
            }
            return vec![PadAction::ToggleMute(t)];
        }
        let Some((col, row)) = ev.pad.grid_pos() else { return Vec::new() };
        match self.view {
            PadView::Steps => {
                let track = row as usize;
                self.track = track;
                vec![PadAction::ToggleStep { track, step: self.half * 8 + col as usize }]
            }
            PadView::Drums => match row {
                0 => vec![PadAction::SelectPattern(col as usize)],
                1 => vec![PadAction::ToggleMute(col as usize)],
                2 | 3 => Vec::new(),
                _ => {
                    let Some(track) = drum_track(col, row) else { return Vec::new() };
                    self.track = track;
                    let note = proj.tracks.get(track).map(|t| t.pad_note(proj.root)).unwrap_or(60);
                    self.held.push((ev.pad, track, note));
                    vec![PadAction::NoteOn { track, note, vel }]
                }
            },
            PadView::Keys => {
                let track = self.track;
                let note = Self::key_note(proj, track, col, row);
                self.held.push((ev.pad, track, note));
                vec![PadAction::NoteOn { track, note, vel }]
            }
        }
    }

    /// Het patroon dat de Launchpad laat zien: tijdens het afspelen van een rij het spelende.
    pub fn shown_pattern(proj: &BeatProject, look: &PadLook) -> usize {
        match look.pos {
            Some((p, _)) if look.playing && proj.chain_on => p,
            _ => proj.current,
        }
    }

    pub fn render(&self, proj: &BeatProject, look: &PadLook) -> Frame {
        let mut f = Frame::default();
        let pulse = 0.5 + 0.5 * ((look.now * 5.0) as f32).sin();
        let shown = Self::shown_pattern(proj, look);
        let play_step = look.pos.filter(|(p, _)| *p == shown).map(|(_, s)| s);
        match self.view {
            PadView::Steps => {
                for (t, tr) in proj.tracks.iter().enumerate().take(8) {
                    let audible = proj.audible(t);
                    for c in 0..8u8 {
                        let step = self.half * 8 + c as usize;
                        let on = proj.has_step(shown, t, step);
                        let mut col = if on {
                            let base = if proj.accent_at(shown, t, step) { tr.color.lerp(Rgb::WHITE, 0.35) } else { tr.color };
                            if audible { base } else { base.scale(0.22) }
                        } else {
                            tr.color.scale(if step.is_multiple_of(4) { 0.1 } else { 0.045 })
                        };
                        if play_step == Some(step) {
                            col = if on { Rgb::WHITE } else { col.lerp(Rgb::WHITE, 0.25) };
                        }
                        f.set(Pad::grid(c, t as u8), col);
                    }
                }
                self.draw_mutes(&mut f, proj, look);
            }
            PadView::Drums => {
                for p in 0..PATTERNS.min(8) {
                    let empty = proj.patterns[p].is_empty();
                    let playing = look.playing && look.pos.is_some_and(|(pp, _)| pp == p);
                    let col = if p == proj.current {
                        Rgb::WHITE
                    } else if playing {
                        VIEW_COLOR.scale(0.4 + 0.6 * pulse)
                    } else if empty {
                        Rgb::WHITE.scale(0.04)
                    } else {
                        Rgb::WHITE.scale(0.25)
                    };
                    f.set(Pad::grid(p as u8, 0), col);
                }
                for (t, tr) in proj.tracks.iter().enumerate().take(8) {
                    let c = if proj.audible(t) { tr.color.scale(0.6) } else { tr.color.scale(0.05) };
                    f.set(Pad::grid(t as u8, 1), c);
                }
                for s in 0..STEPS {
                    let any = (0..proj.tracks.len()).any(|t| proj.has_step(shown, t, s));
                    let mut c = if any { Rgb::WHITE.scale(0.16) } else { Rgb::WHITE.scale(if s % 4 == 0 { 0.07 } else { 0.025 }) };
                    if play_step == Some(s) {
                        c = Rgb::WHITE;
                    }
                    f.set(Pad::grid((s % 8) as u8, 2 + (s / 8) as u8), c);
                }
                for row in 4..8u8 {
                    for col in 0..8u8 {
                        let Some(t) = drum_track(col, row) else { continue };
                        let Some(tr) = proj.tracks.get(t) else { continue };
                        let held = self.held.iter().any(|h| h.1 == t);
                        let base = if proj.audible(t) { tr.color.scale(0.35) } else { tr.color.scale(0.06) };
                        let k = if held { 1.0 } else { look.flash[t] };
                        f.set(Pad::grid(col, row), base.lerp(tr.color.lerp(Rgb::WHITE, 0.4), k));
                    }
                }
                self.draw_mutes(&mut f, proj, look);
            }
            PadView::Keys => {
                let tr = &proj.tracks[self.track.min(proj.tracks.len() - 1)];
                for row in 0..8u8 {
                    for col in 0..8u8 {
                        let pad = Pad::grid(col, row);
                        let note = Self::key_note(proj, self.track, col, row);
                        let held = self.held.iter().any(|h| h.0 == pad);
                        let c = if held {
                            Rgb::WHITE
                        } else if tr.sound.is_drum() {
                            tr.color.scale(0.3)
                        } else if (note as i32 - proj.root as i32).rem_euclid(12) == 0 {
                            tr.color
                        } else if proj.scale.contains(proj.root, note) {
                            Rgb::WHITE.scale(0.14)
                        } else {
                            Rgb::WHITE.scale(0.025)
                        };
                        f.set(pad, c);
                    }
                }
                for (t, x) in proj.tracks.iter().enumerate().take(8) {
                    let c = if t == self.track { x.color } else { x.color.scale(0.1) };
                    f.set(Pad::right(t as u8), c.lerp(Rgb::WHITE, look.flash[t] * 0.4));
                }
            }
        }
        // Bovenrij.
        let dim = 0.1;
        f.set(Pad::top(0), if look.playing { Rgb::GREEN } else { Rgb::GREEN.scale(0.15 + 0.2 * pulse) });
        f.set(Pad::top(1), if look.recording { Rgb::RED.scale(0.5 + 0.5 * pulse) } else { Rgb::RED.scale(0.12) });
        for h in 0..2 {
            let c = if self.half == h {
                if self.follow && look.playing { Rgb::WHITE.scale(0.45 + 0.4 * pulse) } else { Rgb::WHITE.scale(0.85) }
            } else {
                Rgb::WHITE.scale(0.08)
            };
            f.set(Pad::top(2 + h as u8), c);
        }
        for (i, v) in PadView::ALL.iter().enumerate() {
            f.set(Pad::top(4 + i as u8), if *v == self.view { VIEW_COLOR } else { VIEW_COLOR.scale(dim) });
        }
        let beat_k = look.pos.map(|(_, s)| if s % 4 == 0 { 1.0 } else { 0.35 }).unwrap_or(0.35);
        f.set(Pad::top(7), if proj.metronome { Rgb::YELLOW.scale(beat_k) } else { Rgb::YELLOW.scale(0.08) });
        f.set(Pad::new(9, 9), proj.tracks.get(self.track).map(|t| t.color.scale(0.5)).unwrap_or(Rgb::BLACK));
        f
    }

    fn draw_mutes(&self, f: &mut Frame, proj: &BeatProject, look: &PadLook) {
        for (t, tr) in proj.tracks.iter().enumerate().take(8) {
            let c = if proj.audible(t) { tr.color.scale(0.7).lerp(Rgb::WHITE, look.flash[t] * 0.5) } else { tr.color.scale(0.06) };
            f.set(Pad::right(t as u8), c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(p: Pad) -> PadEvent {
        PadEvent { pad: p, pressed: true, velocity: 127 }
    }

    fn release(p: Pad) -> PadEvent {
        PadEvent { pad: p, pressed: false, velocity: 0 }
    }

    #[test]
    fn steps_view_toggles_the_right_step() {
        let proj = BeatProject::new("t");
        let mut b = BeatPads::default();
        assert_eq!(b.handle(press(Pad::grid(3, 2)), &proj), vec![PadAction::ToggleStep { track: 2, step: 3 }]);
        b.handle(press(Pad::top(3)), &proj);
        assert_eq!(b.half, 1);
        assert!(!b.follow);
        assert_eq!(b.handle(press(Pad::grid(0, 7)), &proj), vec![PadAction::ToggleStep { track: 7, step: 8 }]);
        assert_eq!(b.handle(press(Pad::right(4)), &proj), vec![PadAction::ToggleMute(4)]);
        assert_eq!(b.handle(press(Pad::top(0)), &proj), vec![PadAction::TogglePlay]);
    }

    #[test]
    fn drum_pads_play_and_release() {
        let proj = BeatProject::new("t");
        let mut b = BeatPads { view: PadView::Drums, ..Default::default() };
        assert_eq!(b.handle(press(Pad::grid(2, 0)), &proj), vec![PadAction::SelectPattern(2)]);
        // Rechtsonder 2×2 = spoor 8.
        let a = b.handle(press(Pad::grid(7, 7)), &proj);
        assert!(matches!(a[..], [PadAction::NoteOn { track: 7, .. }]));
        assert!(matches!(b.handle(release(Pad::grid(7, 7)), &proj)[..], [PadAction::NoteOff { track: 7, .. }]));
        assert!(b.handle(release(Pad::grid(7, 7)), &proj).is_empty());
    }

    #[test]
    fn keyboard_goes_up_by_scale_and_rows() {
        let proj = BeatProject::new("t");
        let t = 6; // elektrische piano, C3 = 48, mineur
        let low = BeatPads::key_note(&proj, t, 0, 7);
        assert_eq!(low, 48);
        assert_eq!(BeatPads::key_note(&proj, t, 1, 7), 50);
        assert_eq!(BeatPads::key_note(&proj, t, 2, 7), 51);
        // Een rij hoger = drie toonladdertonen (een kwart).
        assert_eq!(BeatPads::key_note(&proj, t, 0, 6), 53);
        let mut b = BeatPads { view: PadView::Keys, ..Default::default() };
        b.handle(press(Pad::right(6)), &proj);
        assert_eq!(b.track, 6);
        assert!(matches!(b.handle(press(Pad::grid(0, 7)), &proj)[..], [PadAction::NoteOn { track: 6, note: 48, .. }]));
        assert_eq!(b.release_all().len(), 1);
    }

    #[test]
    fn render_shows_steps_and_playhead() {
        let mut proj = BeatProject::new("t");
        proj.toggle_step(0, 0, 0);
        let b = BeatPads::default();
        let look = PadLook { now: 0.0, playing: true, recording: false, pos: Some((0, 1)), flash: [0.0; TRACKS] };
        let f = b.render(&proj, &look);
        assert_eq!(f.get(Pad::grid(0, 0)), proj.tracks[0].color);
        assert!(f.get(Pad::grid(1, 3)).max_channel() > f.get(Pad::grid(2, 3)).max_channel());
        assert_eq!(f.get(Pad::top(0)), Rgb::GREEN);
    }
}
