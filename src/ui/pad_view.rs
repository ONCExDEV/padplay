//! Virtuele Launchpad op het scherm: toont precies wat de echte laat zien (of de aanwijzingen),
//! en is met de muis te bespelen.

use super::theme;
use crate::device::{Frame, Pad, PadKind};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

/// De "stip" die je volgt: waar je moet drukken en hoe dichtbij het moment is.
#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub pad: Pad,
    /// 0 = nog ver weg, 1 = nu drukken.
    pub progress: f32,
    pub color: Color32,
}

#[derive(Default)]
pub struct PadOptions<'a> {
    pub guides: &'a [Guide],
    /// Geselecteerde pads (Studio).
    pub selected: &'a [Pad],
    /// Pictogrammen op de bovenrij tonen.
    pub top_icons: Option<[&'a str; 8]>,
    /// Tekst op de rechterknoppen.
    pub right_labels: Option<[&'a str; 8]>,
    /// Tekst in de pads (editor: nummer van het stukje).
    pub pad_text: Option<&'a dyn Fn(Pad) -> Option<String>>,
    /// Pad waar iets op losgelaten kan worden (slepen van een preset).
    pub drop_target: Option<Pad>,
}

#[derive(Default, Debug)]
pub struct PadResponse {
    pub pressed: Vec<Pad>,
    pub released: Vec<Pad>,
    pub hovered: Option<Pad>,
    /// Slepen van pad naar pad (editor), bij loslaten.
    pub dragged: Option<(Pad, Pad)>,
    pub clicked: Option<Pad>,
    /// Pad waarop met rechts geklikt is (voor een menu).
    pub secondary: Option<Pad>,
    /// Het hele apparaat, om er een rechtsklikmenu aan te hangen.
    pub response: Option<egui::Response>,
}

/// Toestand die tussen frames bewaard moet blijven (welke pad de muis vasthoudt).
#[derive(Default)]
pub struct PadState {
    pub mouse_pad: Option<Pad>,
    pub drag_from: Option<Pad>,
}

fn cell_rect(origin: Pos2, cell: f32, pad: Pad) -> Rect {
    // Kolom 0..8 = x 1..9, rij 0 = bovenrij (y=9).
    let col = pad.x as f32 - 1.0;
    let row = 9.0 - pad.y as f32;
    let gap = cell * 0.12;
    Rect::from_min_size(Pos2::new(origin.x + col * cell + gap / 2.0, origin.y + row * cell + gap / 2.0), Vec2::splat(cell - gap))
}

fn all_pads() -> impl Iterator<Item = Pad> {
    let grid = Pad::all_grid();
    let top = (0..8u8).map(Pad::top);
    let right = (0..8u8).map(Pad::right);
    grid.chain(top).chain(right).chain(std::iter::once(Pad::new(9, 9)))
}

pub fn launchpad(ui: &mut egui::Ui, frame: &Frame, size: f32, state: &mut PadState, opts: &PadOptions) -> PadResponse {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(24.0));
    let mut out = PadResponse::default();
    // Behuizing: donker, rond, met een zachte schaduw en zonder randen.
    let radius_body = CornerRadius::same((size * 0.045).clamp(12.0, 26.0) as u8);
    let shadow = egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(46) };
    painter.add(shadow.as_shape(rect, radius_body));
    painter.rect_filled(rect, radius_body, theme::DEVICE());
    let margin = size * 0.045;
    let inner = rect.shrink(margin);
    let cell = inner.width() / 9.0;
    let origin = inner.min;

    let pointer = ui.input(|i| i.pointer.interact_pos());
    let pad_at = |p: Pos2| -> Option<Pad> { all_pads().find(|pad| cell_rect(origin, cell, *pad).expand(cell * 0.05).contains(p)) };
    out.hovered = pointer.filter(|p| rect.contains(*p)).and_then(pad_at);

    for pad in all_pads() {
        let r = cell_rect(origin, cell, pad);
        let c = frame.get(pad);
        let kind = pad.kind();
        let lit = !c.is_off();
        let radius = match kind {
            PadKind::Grid => CornerRadius::same((cell * 0.16) as u8),
            PadKind::Logo => CornerRadius::same((cell * 0.22) as u8),
            _ => CornerRadius::same((cell * 0.5) as u8),
        };
        // Randknoppen zijn kleiner en rond, zoals op de Mini MK3.
        let shrink = if kind == PadKind::Grid { 0.0 } else { cell * 0.16 };
        let r = r.shrink(shrink);
        let col = theme::led(c);
        let hovered = Some(pad) == out.hovered;
        let off = if kind == PadKind::Grid { theme::DEVICE_PAD } else { theme::DEVICE_SIDE };
        let fill = if lit {
            col
        } else if hovered {
            off.lerp_to_gamma(Color32::WHITE, 0.08)
        } else {
            off
        };
        painter.rect_filled(r, radius, fill);
        if lit && hovered {
            painter.rect_filled(r, radius, Color32::from_white_alpha(30));
        }
        if opts.selected.contains(&pad) {
            painter.rect_stroke(r.expand(cell * 0.045), radius, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
        }
        if opts.drop_target == Some(pad) {
            painter.rect_stroke(r.expand(cell * 0.045), radius, Stroke::new(2.5, theme::ACCENT()), StrokeKind::Outside);
        }
        let text_col = if lit && c.max_channel() > 140 { Color32::from_black_alpha(190) } else { theme::DEVICE_TEXT };
        if let (Some(icons), Some(i)) = (opts.top_icons, pad.top_index()) {
            painter.text(r.center(), Align2::CENTER_CENTER, icons[i as usize], FontId::proportional(cell * 0.32), text_col);
        }
        if let (Some(labels), Some(i)) = (opts.right_labels, pad.right_index()) {
            painter.text(r.center(), Align2::CENTER_CENTER, labels[i as usize], FontId::proportional(cell * 0.28), text_col);
        }
        if let Some(f) = opts.pad_text
            && let Some(t) = f(pad)
        {
            painter.text(r.center(), Align2::CENTER_CENTER, t, FontId::monospace(cell * 0.24), text_col);
        }
    }

    // Volg-stippen met naderende ring.
    for g in opts.guides {
        let r = cell_rect(origin, cell, g.pad);
        let center = r.center();
        let p = g.progress.clamp(0.0, 1.0);
        let ring = cell * (0.48 + 1.3 * (1.0 - p));
        let alpha = (0.35 + 0.65 * p).min(1.0);
        painter.circle_stroke(center, ring, Stroke::new(2.5 + 2.0 * p, g.color.gamma_multiply(alpha)));
        painter.circle_filled(center, cell * (0.16 + 0.06 * p), Color32::WHITE);
        painter.circle_stroke(center, cell * (0.16 + 0.06 * p), Stroke::new(2.0, g.color));
    }

    // Muis: indrukken / loslaten / slepen. Op gebeurtenissen gebaseerd, zodat ook een
    // supersnelle klik (indrukken en loslaten in hetzelfde beeldje) telt.
    let (events, down, latest) = ui.input(|i| {
        let ev: Vec<(Pos2, bool)> = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } => Some((*pos, *pressed)),
                _ => None,
            })
            .collect();
        (ev, i.pointer.primary_down(), i.pointer.latest_pos())
    });
    if response.secondary_clicked() {
        out.secondary = response.interact_pointer_pos().and_then(pad_at);
    }
    out.response = Some(response);
    let mut pressed_now = false;
    let mut released = false;
    let mut release_pos = latest;
    for (pos, is_press) in events {
        if is_press {
            if rect.contains(pos) && ui.ctx().layer_id_at(pos).is_none_or(|l| l == ui.layer_id()) {
                let p = pad_at(pos);
                if let Some(p) = p {
                    out.pressed.push(p);
                }
                state.mouse_pad = p;
                state.drag_from = p;
                pressed_now = true;
            }
        } else {
            released = true;
            release_pos = Some(pos);
        }
    }
    if down && !pressed_now && state.drag_from.is_some() {
        // Over de pads schuiven = volgende pad indrukken.
        if let Some(under) = latest.and_then(pad_at).filter(|u| Some(*u) != state.mouse_pad) {
            if let Some(old) = state.mouse_pad {
                out.released.push(old);
            }
            out.pressed.push(under);
            state.mouse_pad = Some(under);
        }
    }
    if released || (!down && state.drag_from.is_some()) {
        if let Some(old) = state.mouse_pad.take() {
            out.released.push(old);
        }
        if let Some(from) = state.drag_from.take() {
            match release_pos.and_then(pad_at) {
                Some(to) if to != from => out.dragged = Some((from, to)),
                Some(to) => out.clicked = Some(to),
                None => {}
            }
        }
    }
    out
}

/// Klein label voor een pad (kolom-letter + rij-nummer), bv. "C3".
pub fn pad_name(p: Pad) -> String {
    match p.grid_pos() {
        Some((c, r)) => format!("{}{}", (b'A' + c) as char, r + 1),
        None => "-".into(),
    }
}
