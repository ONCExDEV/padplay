//! Studio › Licht: een hele lichtshow met één knop, en hem meteen zien op de muziek.

use super::designer::switch;
use super::editor::StudioTab;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::Pad;
use crate::lights::LightFx;
use crate::lights::autoshow::{self, Mood, Plan, SCHEMES};
use crate::song::map::SongMap;
use eframe::egui::{self, CornerRadius, Rect, Sense, Stroke, Vec2, pos2};

/// Zo lang (s) duurt het voorbeeld.
const PREVIEW: f64 = 20.0;

#[derive(Default)]
pub struct AutoShow {
    plan: Plan,
    /// De cover zoals hij was toen het venstertje openging: elke keuze begint daar weer.
    base: Option<(String, SongMap)>,
    made: bool,
    running: Option<Running>,
}

/// Het voorbeeld dat nu loopt.
struct Running {
    from: f64,
    to: f64,
    since: f64,
    next: usize,
}

enum Act {
    Make,
    Watch,
    Stop,
}

impl App {
    /// De knop in de werkbalk met zijn venstertje.
    pub(super) fn autoshow_button(&mut self, ui: &mut egui::Ui, now: f64, tight: bool) {
        let tip = t!("Lichtshow: lichten voor de hele cover, vanzelf passend bij het liedje", "Light show: lights for the whole cover, matched to the song automatically");
        let b = if tight { theme::icon_button(ui, icon::BOLT, tip) } else { theme::button(ui, icon::BOLT, t!("Lichtshow", "Light show")).on_hover_text(tip) };
        let mut act = None;
        let open = egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(292.0).show(|ui| act = self.autoshow_panel(ui)).is_some();
        if !open {
            self.autoshow.base = None;
            self.autoshow.made = false;
        }
        match act {
            Some(Act::Make) => {
                self.studio_undoable(|a| a.autoshow_make());
                self.autoshow_watch(now);
            }
            Some(Act::Watch) => self.autoshow_watch(now),
            Some(Act::Stop) => self.autoshow_stop(),
            None => {}
        }
    }

    fn autoshow_panel(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let mut act = None;
        let before = self.autoshow.plan;
        let s = &mut self.autoshow;
        ui.set_width(276.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        // Een menu maakt knoppen smaller; dit zijn gewone knoppen.
        ui.spacing_mut().button_padding = Vec2::new(12.0, 5.0);
        ui.add_space(4.0);
        let at = Mood::ALL.iter().position(|m| *m == s.plan.mood).unwrap_or(1);
        if let Some(i) = theme::segmented(ui, &Mood::ALL.map(Mood::name), at, &Mood::ALL.map(Mood::hint)) {
            s.plan.mood = Mood::ALL[i];
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, (name, colors)) in SCHEMES.iter().enumerate() {
                if scheme_button(ui, name, colors, s.plan.scheme == i) {
                    s.plan.scheme = i;
                }
            }
        });
        switch(
            ui,
            t!("Randknoppen doen mee", "Include the edge buttons"),
            t!("Ook de knoppen boven en rechts lichten op met de muziek", "The buttons at the top and right light up with the music too"),
            &mut s.plan.edge,
        );
        let changed = s.plan != before;
        ui.horizontal(|ui| {
            if s.made {
                if theme::button(ui, icon::DICE, t!("Andere", "Another")).on_hover_text(t!("Zelfde sfeer en kleuren, andere lichten", "Same mood and colours, different lights")).clicked() {
                    s.plan.seed = s.plan.seed.wrapping_add(1);
                    act = Some(Act::Make);
                }
                if s.running.is_some() {
                    if theme::button(ui, icon::STOP, "Stop").clicked() {
                        act = Some(Act::Stop);
                    }
                } else if theme::button(ui, icon::PLAY, t!("Bekijken", "Watch")).clicked() {
                    act = Some(Act::Watch);
                }
            } else if theme::primary_button(ui, icon::BOLT, t!("Maak de lichtshow", "Make the light show"))
                .on_hover_text(t!("Vervangt de lichten van deze cover. Ctrl+Z zet alles terug", "Replaces the lights of this cover. Ctrl+Z brings everything back"))
                .clicked()
            {
                act = Some(Act::Make);
            }
        });
        // Daarna werkt elke keuze meteen.
        if changed && s.made {
            act = Some(Act::Make);
        }
        act
    }

    fn autoshow_make(&mut self) {
        let Some(song) = self.game.song.as_mut() else { return };
        song.map.unfocus_press();
        song.map.take_back_drums();
        if self.autoshow.base.as_ref().is_none_or(|b| b.0 != song.key) {
            self.autoshow.base = Some((song.key.clone(), song.map.clone()));
        }
        if let Some((_, base)) = &self.autoshow.base {
            song.map = base.clone();
        }
        autoshow::make(&mut song.map, &song.analysis, self.autoshow.plan);
        self.autoshow.made = true;
        self.editor.press = None;
        self.editor.layer = 0;
        self.save_map();
    }

    /// Het drukste stuk van het liedje afspelen met de lichten erbij.
    fn autoshow_watch(&mut self, now: f64) {
        let Some(song) = &self.game.song else { return };
        let a = &song.analysis;
        // Begint iets voor het hardste deel, dan zie je het ook losbarsten.
        let loud = (0..a.sections.len()).max_by(|x, y| a.sections[*x].energy.total_cmp(&a.sections[*y].energy).then(y.cmp(x)));
        let start = loud.and_then(|i| a.bars.get(a.sections[i].start_bar.saturating_sub(2))).copied().unwrap_or(0.0);
        let to = (start + PREVIEW).min(a.duration);
        let next = song.map.slices.iter().position(|s| s.start >= start - 0.02).unwrap_or(song.map.slices.len());
        self.editor.fx_engine.clear();
        self.preview(start, to);
        self.autoshow.running = Some(Running { from: start, to, since: now, next });
    }

    pub(super) fn autoshow_stop(&mut self) {
        if self.autoshow.running.take().is_some()
            && let Some(a) = &self.game.audio
        {
            a.stop_all();
        }
    }

    /// Elke frame: de pads die nu klinken laten oplichten.
    pub(super) fn autoshow_tick(&mut self, now: f64) {
        let Some(r) = &mut self.autoshow.running else { return };
        let here = self.tab == Tab::Studio && self.editor.sub == StudioTab::Light;
        let (Some(song), true) = (&self.game.song, here) else {
            self.autoshow_stop();
            return;
        };
        // Het geluid bepaalt de tijd; net na het starten is er nog geen positie.
        let heard = self.game.audio.as_ref().and_then(|a| Some(a.position()? - a.output_latency()));
        let t = match heard {
            Some(t) if now - r.since > 0.2 => t,
            _ => r.from + now - r.since,
        };
        // Klaar, gestopt of iets anders gekozen om te horen.
        if !self.editor.previewing(r.from, r.to) || now - r.since > 0.5 && (heard.is_none() || t < r.from - 0.5 || t > r.to) {
            self.autoshow.running = None;
            return;
        }
        let mut press: Vec<(Vec<LightFx>, Pad, crate::lights::LayerOrder)> = Vec::new();
        while let Some(s) = song.map.slices.get(r.next).filter(|s| s.start <= t && s.start < r.to) {
            for g in s.groups() {
                if let Some(grp) = song.map.groups.get(g).filter(|g| g.placed()) {
                    let (l, order) = song.map.press_lights(r.next, g);
                    press.push((l.to_vec(), grp.pad, order));
                    self.editor.page = grp.page;
                }
            }
            r.next += 1;
        }
        for (l, pad, order) in press {
            if let Some((c, row)) = pad.grid_pos() {
                self.editor.pad_presses[row as usize * 8 + c as usize] = now;
            }
            self.editor.fx_engine.trigger_ordered(&l, pad, now, 1.0, order);
        }
        self.ctx.request_repaint();
    }
}

/// Een rondje kleuren: de kleuren als taartpunten, of een ring voor "van de cover".
fn scheme_button(ui: &mut egui::Ui, name: &str, colors: &[crate::device::Rgb], selected: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(33.0), Sense::click());
    let p = ui.painter();
    if selected || r.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), if selected { theme::ACCENT_DIM() } else { theme::HOVER() });
    }
    if selected {
        p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.5, theme::ACCENT()), egui::StrokeKind::Inside);
    }
    let area = Rect::from_center_size(rect.center(), Vec2::splat(19.0));
    if colors.is_empty() {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, icon::GRID, egui::FontId::proportional(15.0), theme::MUTED());
    } else {
        let w = area.width() / colors.len() as f32;
        for (i, c) in colors.iter().enumerate() {
            let x = area.left() + i as f32 * w;
            let bar = Rect::from_min_max(pos2(x, area.top()), pos2(x + w, area.bottom()));
            let mut round = CornerRadius::ZERO;
            if i == 0 {
                (round.nw, round.sw) = (5, 5);
            }
            if i + 1 == colors.len() {
                (round.ne, round.se) = (5, 5);
            }
            p.rect_filled(bar, round, theme::led(*c));
        }
    }
    r.on_hover_text(crate::lights::names::shown(name)).clicked()
}
