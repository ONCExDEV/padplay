//! Verschuifbare en inklapbare zijpanelen (C2). Eén scheiding tussen inhoud en paneel: slepen
//! verandert de breedte, dubbelklik zet de standaardbreedte terug, het pijltje klapt het paneel
//! in of uit. De stand staat per paneel in `Config::panes`.

use super::theme::{self, icon};
use crate::config::Config;
use eframe::egui::{self, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};

/// Breedte van de scheiding zelf (hier staat ook het in-/uitklapknopje).
pub const STRIP_W: f32 = 24.0;

/// Vaste gegevens van één paneel.
#[derive(Clone, Copy)]
pub struct Pane {
    pub id: &'static str,
    pub min: f32,
    pub max: f32,
    /// Staat het paneel rechts van de scheiding (slepen naar links maakt het breder)?
    pub on_right: bool,
}

/// Breedte binnen de grenzen; een ongeldige waarde wordt de ondergrens.
pub fn fit_width(w: f32, min: f32, max: f32) -> f32 {
    let max = max.max(min);
    if w.is_finite() { w.clamp(min, max) } else { min }
}

/// Nieuwe breedte na het slepen van de scheiding met `dx` pixels naar rechts.
pub fn dragged_width(current: f32, dx: f32, on_right: bool, min: f32, max: f32) -> f32 {
    fit_width(if on_right { current - dx } else { current + dx }, min, max)
}

impl Pane {
    /// Breedte van het paneel nu: eigen breedte, anders `default`, binnen de grenzen en met
    /// `room` als bovengrens (zodat de inhoud ernaast bruikbaar blijft). Ingeklapt: 0.
    pub fn width(&self, cfg: &Config, default: f32, room: f32) -> f32 {
        if !cfg.pane_open(self.id) {
            return 0.0;
        }
        fit_width(cfg.pane_width(self.id).unwrap_or(default), self.min, self.max.min(room.max(self.min)))
    }

    pub fn is_open(&self, cfg: &Config) -> bool {
        cfg.pane_open(self.id)
    }

    /// Tekent de scheiding (hoogte `height`) en verwerkt slepen, dubbelklik en inklappen.
    /// `current` is de breedte die dit beeld gebruikte, `room` de ruimte voor het paneel.
    pub fn splitter(&self, ui: &mut egui::Ui, cfg: &mut Config, height: f32, current: f32, room: f32) {
        let open = cfg.pane_open(self.id);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(STRIP_W, height.max(120.0)), Sense::hover());
        let base = ui.scope_id().with(("pane", self.id));
        let btn = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 14.0), Vec2::splat(22.0));
        let toggle = ui.interact(btn, base.with("toggle"), Sense::click());
        let drag_rect = Rect::from_min_max(Pos2::new(rect.left(), btn.bottom() + 6.0), rect.right_bottom());
        let drag = ui.interact(drag_rect, base.with("drag"), if open { Sense::click_and_drag() } else { Sense::hover() });
        let hot = open && (drag.hovered() || drag.dragged());
        if hot {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let mid = rect.center().x;
        let p = ui.painter();
        p.line_segment([Pos2::new(mid, drag_rect.top()), Pos2::new(mid, drag_rect.bottom() - 8.0)], Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { theme::ACCENT() } else { theme::line(0.12) }));
        // Pijltje wijst de kant waarheen het paneel inklapt (open) of uitklapt (dicht).
        let towards_right = self.on_right == open;
        let glyph = if towards_right { icon::NEXT } else { icon::PREV };
        let col = if toggle.hovered() { theme::TEXT() } else { theme::MUTED() };
        if toggle.hovered() {
            p.rect_filled(btn, egui::CornerRadius::same(6), theme::HOVER());
        }
        p.text(btn.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(12.0), col);
        toggle.clone().on_hover_text(if open { t!("Paneel inklappen", "Collapse panel") } else { t!("Paneel uitklappen", "Expand panel") });
        if toggle.clicked() {
            cfg.set_pane(self.id, cfg.pane_width(self.id), !open);
            cfg.save();
        }
        if !open {
            return;
        }
        if drag.dragged() {
            let w = dragged_width(current, drag.drag_delta().x, self.on_right, self.min, self.max.min(room.max(self.min)));
            cfg.set_pane(self.id, Some(w), true);
        }
        if drag.drag_stopped() {
            cfg.save();
        }
        if drag.double_clicked() {
            cfg.set_pane(self.id, None, true);
            cfg.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Pane = Pane { id: "test", min: 200.0, max: 500.0, on_right: true };

    #[test]
    fn widths_stay_within_limits() {
        assert_eq!(fit_width(100.0, 200.0, 500.0), 200.0);
        assert_eq!(fit_width(900.0, 200.0, 500.0), 500.0);
        assert_eq!(fit_width(f32::NAN, 200.0, 500.0), 200.0);
        // Omgekeerde grenzen geven geen paniek.
        assert_eq!(fit_width(300.0, 400.0, 100.0), 400.0);
    }

    #[test]
    fn dragging_direction_depends_on_side() {
        // Paneel rechts: naar links slepen (dx < 0) maakt breder.
        assert_eq!(dragged_width(300.0, -40.0, true, 200.0, 500.0), 340.0);
        // Paneel links: naar rechts slepen maakt breder.
        assert_eq!(dragged_width(300.0, 40.0, false, 200.0, 500.0), 340.0);
        assert_eq!(dragged_width(300.0, 400.0, false, 200.0, 500.0), 500.0);
    }

    #[test]
    fn pane_width_uses_default_custom_and_closed() {
        let mut c = Config::default();
        assert_eq!(P.width(&c, 320.0, 1000.0), 320.0);
        // Te weinig ruimte: smaller, maar nooit onder de ondergrens.
        assert_eq!(P.width(&c, 320.0, 260.0), 260.0);
        assert_eq!(P.width(&c, 320.0, 100.0), 200.0);
        c.set_pane("test", Some(450.0), true);
        assert_eq!(P.width(&c, 320.0, 1000.0), 450.0);
        c.set_pane("test", Some(450.0), false);
        assert_eq!(P.width(&c, 320.0, 1000.0), 0.0);
        assert!(!P.is_open(&c));
        // Weer openen onthoudt de eigen breedte.
        c.set_pane("test", c.pane_width("test"), true);
        assert_eq!(P.width(&c, 320.0, 1000.0), 450.0);
    }
}
