//! Live effecten onder je vingers: op het Podium, in Samples en in de Looper.

use super::theme;
use super::{App, Tab};
use crate::audio::perform::{EFFECTS, Effect};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use eframe::egui::{self, Align2, FontId, Rect, pos2};

/// Zo sterk is een effect op een losse knop (zonder sterkte te kiezen).
const STRONG: f32 = 0.75;

#[derive(Default)]
pub struct PerformState {
    /// Hoe sterk elk effect nu aan staat.
    on: [f32; EFFECTS],
    /// Welke pad het aan houdt (pagina Effecten in de Looper).
    held: [Option<Pad>; EFFECTS],
    beat: f32,
    tab: Option<Tab>,
}

impl App {
    /// Een effect aan of uit.
    pub(super) fn perform_set(&mut self, i: usize, amount: f32) {
        if i >= EFFECTS || self.perform.on[i] == amount {
            return;
        }
        self.perform.on[i] = amount;
        if let Some(a) = &self.game.audio {
            a.perform(i as u8, amount);
        }
    }

    /// Een knop op de rechterrij.
    pub(super) fn perform_button(&mut self, i: usize, pressed: bool) {
        self.perform_set(i, if pressed { STRONG } else { 0.0 });
    }

    /// Een pad op de effectenpagina: kolom = effect, hoger = sterker.
    pub(super) fn perform_pad(&mut self, ev: PadEvent) {
        let i = (ev.pad.x as usize).wrapping_sub(1);
        if !ev.pad.is_grid() || i >= EFFECTS {
            return;
        }
        if ev.pressed {
            self.perform.held[i] = Some(ev.pad);
            self.perform_set(i, f32::from(ev.pad.y) / 8.0);
        } else if self.perform.held[i] == Some(ev.pad) {
            self.perform.held[i] = None;
            self.perform_set(i, 0.0);
        }
    }

    /// Elke frame: het tempo doorgeven, en alles uit zodra je naar een ander scherm gaat.
    pub(super) fn perform_tick(&mut self) {
        if self.perform.tab != Some(self.tab) {
            self.perform.tab = Some(self.tab);
            if self.perform.on.iter().any(|x| *x > 0.0) {
                self.perform.on = [0.0; EFFECTS];
                self.perform.held = [None; EFFECTS];
                if let Some(a) = &self.game.audio {
                    a.perform_off();
                }
            }
        }
        let bpm = match self.tab {
            Tab::Looper => self.looper.session.bpm,
            Tab::Samples => self.samples_bpm().unwrap_or(120.0),
            _ => self.game.song.as_ref().map_or(120.0, |s| s.analysis.bpm),
        };
        let beat = (60.0 / bpm.clamp(30.0, 300.0)) as f32;
        if beat != self.perform.beat
            && let Some(a) = &self.game.audio
        {
            self.perform.beat = beat;
            a.perform_beat(beat);
        }
    }

    /// Een andere geluidskaart begint zonder effecten en zonder tempo.
    pub(super) fn perform_reset(&mut self) {
        self.perform = PerformState::default();
    }

    pub(super) fn perform_light(&self, i: usize) -> Rgb {
        let Some(e) = Effect::ALL.get(i) else { return Rgb::BLACK };
        e.color().scale(if self.perform.on[i] > 0.0 { 1.0 } else { 0.14 })
    }

    /// De rechterrij als effectknoppen.
    pub(super) fn perform_column(&self, f: &mut Frame, n: usize) {
        for i in 0..n.min(EFFECTS) {
            f.set(Pad::right(i as u8), self.perform_light(i));
        }
    }

    /// De hele Launchpad als effectenpagina.
    pub(super) fn perform_page(&self, f: &mut Frame) {
        for (i, e) in Effect::ALL.into_iter().enumerate() {
            let on = self.perform.on[i];
            for y in 1..=8u8 {
                let level = f32::from(y) / 8.0;
                let k = if on > 0.0 && level <= on + 0.01 { 1.0 } else { 0.03 + 0.14 * level * level };
                f.set(Pad { x: i as u8 + 1, y }, e.color().scale(k));
            }
        }
    }

    /// Namen van de effecten naast de Launchpad, als daar plek voor is.
    pub(super) fn perform_names(&self, ui: &egui::Ui, pads: Rect, n: usize) {
        for (i, e) in Effect::ALL.into_iter().enumerate().take(n) {
            let c = super::pad_view::pad_center(pads, Pad::right(i as u8));
            let on = self.perform.on[i] > 0.0;
            let font = if on { FontId::new(12.5, theme::semibold()) } else { FontId::proportional(12.5) };
            ui.painter().text(pos2(pads.right() + 14.0, c.y), Align2::LEFT_CENTER, e.name(), font, if on { theme::led_vivid(e.color()) } else { egui::Color32::from_gray(110) });
        }
    }
}
