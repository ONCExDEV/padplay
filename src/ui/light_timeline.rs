//! Lichttijdlijn in de Studio: onder de Launchpad de lichtlagen van de gekozen pad als balken op
//! een secondeliniaal. Slepen = later of eerder beginnen, de rechterrand = inkorten of verlengen,
//! de hoekjes bovenaan = in- en uitfaden. "Blijft tot de volgende druk" loopt door tot de rand.

use super::App;
use super::theme::{self, icon};
use crate::lights::LayerOrder;
use crate::lights::fx::{LightFx, MAX_LENGTH, MAX_TIMING};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};

/// Hoogste balk van één laag.
const LANE_H: f32 = 28.0;
const HEAD_H: f32 = 32.0;
/// Hoogte als de tijdlijn weggeduwd is: alleen de kop met het pijltje.
const COLLAPSED_H: f32 = HEAD_H;
const RULER_H: f32 = 18.0;
/// Waar de tijd op wordt afgerond tijdens het slepen (s). Shift = vrij.
const SNAP: f32 = 0.05;

/// Welk deel van een balk je vastpakt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    Move,
    End,
    Start,
    FadeIn,
    FadeOut,
    Freeze,
}

/// Begin (s, vanaf de druk) en duur van elke laag, zoals ze echt spelen.
pub fn layer_spans(layers: &[LightFx], order: LayerOrder) -> Vec<(f64, f64, bool)> {
    order.schedule(layers).map(|(offset, fx)| (offset + fx.wait(), fx.preview_duration(), fx.latched() || fx.held)).collect()
}

/// Mooie stap voor de liniaal bij een bepaalde zichtbare duur.
fn tick_step(total: f64, width: f32) -> f64 {
    let target = total / f64::from((width / 70.0).max(1.0));
    [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0].into_iter().find(|s| *s >= target).unwrap_or(60.0)
}

fn snap(v: f32, free: bool) -> f32 {
    if free { v } else { (v / SNAP).round() * SNAP }
}

impl App {
    /// Hoogte die de tijdlijn nu inneemt (vloeiend tussen ingeklapt en `open`).
    pub(super) fn timeline_height(&self, ctx: &egui::Context, open: f32) -> f32 {
        let t = ctx.animate_bool_with_time(egui::Id::unique("light_tl_open"), !self.cfg.timeline_hidden, 0.18);
        COLLAPSED_H + (open - COLLAPSED_H) * t
    }

    pub(super) fn light_timeline(&mut self, ui: &mut egui::Ui, now: f64) {
        let w = ui.available_width();
        let h = ui.available_height();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::PANEL());
        p.rect_stroke(rect, CornerRadius::same(theme::CARD_RADIUS), Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
        let head = Rect::from_min_size(rect.min, Vec2::new(w, HEAD_H.min(h)));
        // Pijltje rechts: omlaag = tijdlijn wegduwen, omhoog = weer tevoorschijn.
        let hidden = self.cfg.timeline_hidden;
        let fold_r = Rect::from_center_size(Pos2::new(head.right() - 18.0, head.center().y), Vec2::splat(22.0));
        let fold = ui.interact(fold_r, egui::Id::unique("light_tl_fold"), Sense::click());
        if fold.hovered() {
            p.rect_filled(fold_r, CornerRadius::same(4), theme::HOVER());
        }
        p.text(fold_r.center(), Align2::CENTER_CENTER, if hidden { icon::UP } else { icon::DOWN }, FontId::proportional(11.0), theme::TEXT());
        // De hele kop is klikbaar als hij ingeklapt is.
        let head_click = hidden && ui.interact(head, egui::Id::unique("light_tl_head"), Sense::click()).clicked();
        if fold.on_hover_text(if hidden { t!("Tijdlijn tonen", "Show timeline") } else { t!("Tijdlijn wegduwen", "Hide timeline") }).clicked() || head_click {
            self.cfg.timeline_hidden = !hidden;
        }
        let groups = self.selected_groups();
        let title = if groups.len() > 1 {
            tf!("Tijdlijn · {} pads (de eerste wordt getoond)", "Timeline · {} pads (showing the first)", groups.len())
        } else if let Some(k) = self.press_number() {
            tf!("Tijdlijn · alleen druk {k}", "Timeline · press {k} only")
        } else {
            t!("Tijdlijn", "Timeline").to_string()
        };
        p.text(head.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, title, FontId::new(12.0, theme::semibold()), theme::TEXT());
        // Ingeklapt (of bijna): alleen de kop.
        if h < HEAD_H + RULER_H + 24.0 {
            return;
        }
        let Some(g) = groups.first().copied() else { return };
        let Some(song) = &self.game.song else { return };
        let grp = &song.map.groups[g];
        let layers = grp.lights.clone();
        let order = grp.light_order;
        let pad = grp.pad;
        if layers.is_empty() {
            return;
        }
        let spans = layer_spans(&layers, order);
        // Volle lengte van elke animatie (zonder inkorten): het ingekorte deel blijft als schaduw zichtbaar.
        let natural: Vec<f64> = layers.iter().map(|f| LightFx { length: 0.0, ..*f }.preview_duration()).collect();
        let end = spans.iter().zip(&natural).map(|((s, d, latched), nat)| if *latched { s + 0.5 } else { s + d.max(*nat) }).fold(0.0f64, f64::max);
        // Zichtbare duur: alles past, met wat ruimte om te verlengen.
        let total = ui.ctx().animate_value_with_time(egui::Id::unique("light_tl_total"), ((end * 1.25).max(1.0)) as f32, 0.25) as f64;
        let hint = t!(
            "Slepen = verschuiven\nAan de rand slepen = inkorten\nBolletje slepen = faden\nShift = vrij, zonder vastklikken\nRechtsklik = meer",
            "Drag = move\nDrag an edge = shorten\nDrag a dot = fade\nShift = free, without snapping\nRight-click = more"
        );
        let hint_r = Rect::from_center_size(Pos2::new(head.right() - 74.0, head.center().y), Vec2::splat(22.0));
        p.text(hint_r.center(), Align2::CENTER_CENTER, icon::INFO, FontId::proportional(12.0), theme::FAINT());
        ui.interact(hint_r, egui::Id::unique("light_tl_hint"), Sense::hover()).on_hover_text(hint);
        // Afspeelknop: het licht (en het stukje) opnieuw laten zien.
        let play_r = Rect::from_center_size(Pos2::new(head.right() - 46.0, head.center().y), Vec2::splat(22.0));
        let play = ui.interact(play_r, egui::Id::unique("light_tl_play"), Sense::click());
        if play.hovered() {
            p.rect_filled(play_r, CornerRadius::same(4), theme::HOVER());
        }
        p.text(play_r.center(), Align2::CENTER_CENTER, icon::PLAY, FontId::proportional(11.0), theme::TEXT());
        if play.on_hover_text(t!("Voorbeeld afspelen", "Play preview")).clicked() {
            self.studio_press_preview(pad, now);
        }
        // Liniaal.
        let lane_x0 = rect.left() + 12.0;
        let lane_w = w - 24.0;
        let to_x = |t: f64| lane_x0 + (t / total) as f32 * lane_w;
        let ruler = Rect::from_min_size(Pos2::new(rect.left(), head.bottom()), Vec2::new(w, RULER_H));
        let step = tick_step(total, lane_w);
        let mut t = 0.0;
        while t <= total + 1e-6 {
            let x = to_x(t);
            p.line_segment([Pos2::new(x, ruler.bottom() - 5.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, theme::BORDER_STRONG()));
            let label = if step < 1.0 { format!("{t:.2}s").replace(".00s", "s") } else { format!("{t:.0}s") };
            p.text(Pos2::new(x + 3.0, ruler.center().y - 1.0), Align2::LEFT_CENTER, label, FontId::proportional(10.0), theme::FAINT());
            t += step;
        }
        p.line_segment([Pos2::new(rect.left() + 1.0, ruler.bottom()), Pos2::new(rect.right() - 1.0, ruler.bottom())], Stroke::new(1.0, theme::BORDER()));
        // Lagen.
        let lanes = Rect::from_min_max(Pos2::new(rect.left(), ruler.bottom() + 4.0), Pos2::new(rect.right(), rect.bottom() - 6.0));
        let n = layers.len();
        let lane_h = (lanes.height() / n as f32).clamp(8.0, LANE_H);
        let free = ui.input(|i| i.modifiers.shift);
        let drag_id = egui::Id::unique("light_tl_drag");
        let mut changed: Option<(usize, LightFx)> = None;
        let mut select: Option<usize> = None;
        let mut released = false;
        for (i, fx) in layers.iter().enumerate() {
            let y = lanes.top() + i as f32 * lane_h;
            if y + lane_h > lanes.bottom() + 0.5 {
                let more = n - i;
                p.text(Pos2::new(lanes.right() - 10.0, lanes.bottom() - 4.0), Align2::RIGHT_BOTTOM, tf!("+{more} lagen", "+{more} layers"), FontId::proportional(10.5), theme::MUTED());
                break;
            }
            let (start, dur, latched) = spans[i];
            let x0 = to_x(start);
            let x1 = if latched { lanes.right() - 6.0 } else { to_x(start + dur).max(x0 + 4.0) };
            let bar = Rect::from_min_max(Pos2::new(x0, y + 2.0), Pos2::new(x1, y + lane_h - 2.0));
            let selected = i == self.editor.layer;
            let base = theme::led(fx.color);
            let fill = if selected { base } else { base.gamma_multiply(0.7) };
            // Ingekort: het weggeknipte stuk als grijze, doorzichtige schaduw achter de balk.
            if !latched && natural[i] > dur + 0.01 {
                let ghost = Rect::from_min_max(Pos2::new(x1 - 2.0, bar.top()), Pos2::new(to_x(start + natural[i]), bar.bottom()));
                p.rect_filled(ghost, CornerRadius::same(3), Color32::from_white_alpha(18));
                p.rect_stroke(ghost, CornerRadius::same(3), Stroke::new(1.0, Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
            }
            // Faden als hellingen: de balk loopt in de fade-zone schuin op of af.
            let fi = to_x(start + f64::from(fx.fade_in.clamp(0.0, MAX_TIMING))) - x0;
            let fo = if latched { 0.0 } else { x1 - to_x(start + dur - f64::from(fx.fade_out.clamp(0.0, MAX_TIMING))) };
            let (fi, fo) = (fi.clamp(0.0, bar.width()), fo.clamp(0.0, bar.width()));
            let pts = vec![Pos2::new(bar.left(), bar.bottom()), Pos2::new(bar.left() + fi, bar.top()), Pos2::new(bar.right() - fo, bar.top()), Pos2::new(bar.right(), bar.bottom())];
            p.add(egui::Shape::convex_polygon(pts, fill, if selected { Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.8)) } else { Stroke::NONE }));
            if latched {
                // Blijft staan: pijltje aan het eind.
                p.text(Pos2::new(bar.right() - 4.0, bar.center().y), Align2::RIGHT_CENTER, "»", FontId::proportional(lane_h * 0.6), Color32::from_black_alpha(160));
            }
            if lane_h >= 16.0 {
                let name = format!(
                    "{}{}",
                    crate::lights::names::shape(fx),
                    if fx.held {
                        t!(" · zolang je vasthoudt", " · while you hold")
                    } else if latched {
                        t!(" · blijft tot de volgende druk", " · stays until the next press")
                    } else {
                        ""
                    }
                );
                let tclip = bar.shrink2(Vec2::new(6.0, 0.0));
                p.with_clip_rect(tclip.intersect(rect)).text(
                    Pos2::new(tclip.left() + fi.min(20.0), bar.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(10.5),
                    Color32::from_black_alpha(200),
                );
            }
            // Bediening.
            let resp = ui.interact(bar.expand2(Vec2::new(5.0, 0.0)), drag_id.with(i), Sense::click_and_drag());
            // Bolletjes voor opkomen en uitdoven (bovenaan, net binnen de randen); de randen zelf
            // zijn altijd inkorten of verlengen.
            let edge = 7.0;
            let fin_dot = Pos2::new(bar.left() + edge + 3.0 + fi, bar.top() + 1.0);
            let fout_dot = Pos2::new(bar.right() - edge - 3.0 - fo, bar.top() + 1.0);
            let dot_r = 4.0;
            let hover = resp.hover_pos();
            let roomy = bar.width() > 2.0 * edge + 4.0 * dot_r;
            // Stilstaan: een ruitje op het punt waar de animatie blijft staan.
            let freeze_at = fx.freezes().then(|| Pos2::new(to_x(start + f64::from(fx.freeze) * fx.cycle()).min(bar.right() - 4.0).max(bar.left() + 4.0), bar.center().y));
            let grip_at = |pos: Pos2| -> Grip {
                if let Some(f) = freeze_at
                    && (pos.x - f.x).abs() <= 6.0
                {
                    Grip::Freeze
                } else if roomy && pos.distance(fin_dot) <= dot_r + 3.0 {
                    Grip::FadeIn
                } else if roomy && !latched && pos.distance(fout_dot) <= dot_r + 3.0 {
                    Grip::FadeOut
                } else if !latched && pos.x > bar.right() - edge {
                    Grip::End
                } else if pos.x < bar.left() + edge {
                    Grip::Start
                } else {
                    Grip::Move
                }
            };
            // Randgrepen en bolletjes tonen bij aanwijzen of als de laag gekozen is.
            if selected || hover.is_some() {
                let hl = |x: f32| [Pos2::new(x, bar.top() + 3.0), Pos2::new(x, bar.bottom() - 3.0)];
                let g = hover.map(&grip_at);
                let col = |on: bool| if on { Color32::WHITE } else { Color32::from_black_alpha(120) };
                p.line_segment(hl(bar.left() + 2.5), Stroke::new(2.0, col(g == Some(Grip::Start))));
                if !latched {
                    p.line_segment(hl(bar.right() - 2.5), Stroke::new(2.0, col(g == Some(Grip::End))));
                }
                if roomy && lane_h >= 14.0 {
                    p.circle(fin_dot, dot_r, if g == Some(Grip::FadeIn) { Color32::WHITE } else { theme::PANEL() }, Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.7)));
                    if !latched {
                        p.circle(fout_dot, dot_r, if g == Some(Grip::FadeOut) { Color32::WHITE } else { theme::PANEL() }, Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.7)));
                    }
                }
            }
            if let Some(f) = freeze_at {
                let r = 4.5;
                let pts = vec![f + Vec2::new(0.0, -r), f + Vec2::new(r, 0.0), f + Vec2::new(0.0, r), f + Vec2::new(-r, 0.0)];
                p.line_segment([Pos2::new(f.x, bar.top() + 1.0), Pos2::new(f.x, bar.bottom() - 1.0)], Stroke::new(1.0, Color32::from_black_alpha(140)));
                p.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(180))));
            }
            if let Some(pos) = resp.hover_pos() {
                ui.ctx().set_cursor_icon(match grip_at(pos) {
                    Grip::Move => egui::CursorIcon::Grab,
                    _ => egui::CursorIcon::ResizeHorizontal,
                });
            }
            if resp.drag_started()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                ui.data_mut(|d| d.insert_temp(drag_id, (i, grip_at(pos) as u8, *fx)));
                select = Some(i);
            }
            if resp.dragged()
                && let Some((di, grip, orig)) = ui.data(|d| d.get_temp::<(usize, u8, LightFx)>(drag_id))
                && di == i
            {
                let dx = (resp.total_drag_delta().map(|d| d.x).unwrap_or(0.0) / lane_w) as f64 * total;
                let dx = dx as f32;
                let mut nfx = orig;
                let orig_len = orig.preview_duration() as f32;
                match grip {
                    g if g == Grip::Move as u8 => nfx.delay = snap((orig.delay + dx).clamp(0.0, MAX_TIMING), free),
                    g if g == Grip::Start as u8 => {
                        let d = snap((orig.delay + dx).clamp(0.0, MAX_TIMING), free);
                        let moved = d - orig.delay;
                        nfx.delay = d;
                        if !orig.latched() && !orig.held {
                            nfx.length = (orig_len - moved).clamp(0.05, MAX_LENGTH);
                        }
                    }
                    g if g == Grip::End as u8 => nfx.length = snap((orig_len + dx).clamp(0.05, MAX_LENGTH), free).max(0.05),
                    g if g == Grip::FadeIn as u8 => nfx.fade_in = snap((orig.fade_in + dx).clamp(0.0, MAX_TIMING.min(orig_len)), free),
                    g if g == Grip::Freeze as u8 => {
                        let cycle = orig.cycle().max(1e-3) as f32;
                        nfx.freeze = ((orig.freeze * cycle + dx) / cycle).clamp(0.01, 1.0);
                    }
                    _ => nfx.fade_out = snap((orig.fade_out - dx).clamp(0.0, MAX_TIMING.min(orig_len)), free),
                }
                if nfx != *fx {
                    changed = Some((i, nfx));
                }
                // Waarde tijdens het slepen.
                let tip = match grip {
                    g if g == Grip::Move as u8 || g == Grip::Start as u8 => tf!("begint na {:.2} s", "starts after {:.2} s", nfx.delay),
                    g if g == Grip::End as u8 => tf!("duurt {:.2} s", "lasts {:.2} s", nfx.length),
                    g if g == Grip::FadeIn as u8 => tf!("opkomen {:.2} s", "fades in {:.2} s", nfx.fade_in),
                    g if g == Grip::Freeze as u8 => tf!("staat stil op {:.0} % ({:.2} s)", "freezes at {:.0} % ({:.2} s)", nfx.freeze * 100.0, f64::from(nfx.freeze) * nfx.cycle()),
                    _ => tf!("uitdoven {:.2} s", "fades out {:.2} s", nfx.fade_out),
                };
                if let Some(pp) = resp.interact_pointer_pos() {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("light_tl_tip")));
                    let galley = painter.layout_no_wrap(tip, FontId::proportional(11.5), theme::TEXT());
                    let r = Rect::from_min_size(pp + Vec2::new(12.0, -26.0), galley.size() + Vec2::new(12.0, 6.0));
                    painter.rect_filled(r, CornerRadius::same(4), theme::RAISED());
                    painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
                    painter.galley(r.min + Vec2::new(6.0, 3.0), galley, theme::TEXT());
                }
            }
            if resp.drag_stopped() {
                released = true;
                ui.data_mut(|d| d.remove::<(usize, u8, LightFx)>(drag_id));
            }
            if resp.clicked() {
                select = Some(i);
            }
            let mut menu_fx: Option<LightFx> = None;
            resp.on_hover_text(tf!(
                "{}\nbegint na {:.2} s · duurt {} · opkomen {:.2} s · uitdoven {:.2} s",
                "{}\nstarts after {:.2} s · lasts {} · fades in {:.2} s · fades out {:.2} s",
                crate::lights::names::shape(fx),
                start,
                if fx.held {
                    t!("zolang ingedrukt", "while held").to_string()
                } else if latched {
                    t!("tot de volgende druk", "until the next press").to_string()
                } else {
                    format!("{dur:.2} s")
                },
                fx.fade_in,
                fx.fade_out
            ))
            .context_menu(|ui| {
                let mut f = *fx;
                let mut latch = f.latched();
                if ui
                    .checkbox(&mut latch, t!("Blijft tot de volgende druk", "Stays until the next press"))
                    .on_hover_text(t!("Het licht blijft branden tot je een andere pad indrukt, en dooft dan uit", "The light stays on until you press another pad, then fades out"))
                    .changed()
                {
                    f.latch = if latch { 1 } else { 0 };
                    if latch {
                        f.held = false;
                    }
                    menu_fx = Some(f);
                }
                let mut held = f.held;
                if ui
                    .checkbox(&mut held, t!("Blijft zolang je vasthoudt", "Stays while you hold"))
                    .on_hover_text(t!("Het licht blijft zolang je de pad ingedrukt houdt, en dooft uit als je loslaat", "The light stays on while you hold the pad, and fades out when you let go"))
                    .changed()
                {
                    f.held = held;
                    if held {
                        f.latch = 0;
                        f.length = 0.0;
                        if f.freeze <= 0.0 {
                            f.freeze = f.fullest_point(crate::lights::pos(pad));
                        }
                    }
                    menu_fx = Some(f);
                }
                let mut freeze = f.freeze > 0.0;
                if ui
                    .add_enabled(f.latched() || f.held || f.length > 0.0, egui::Checkbox::new(&mut freeze, t!("Stilstaan op het volle beeld", "Freeze on the full picture")))
                    .on_hover_text(t!(
                        "De animatie loopt tot het ruitje en blijft daar op volle kleur staan tot het licht uitdooft",
                        "The animation runs up to the diamond and stays there in full colour until the light fades out"
                    ))
                    .on_disabled_hover_text(t!(
                        "Alleen bij een licht dat blijft (tot de volgende druk, zolang je vasthoudt of een aantal seconden)",
                        "Only for lights that stay on (until the next press, while you hold or for a number of seconds)"
                    ))
                    .changed()
                {
                    f.freeze = if freeze { f.fullest_point(crate::lights::pos(pad)) } else { 0.0 };
                    menu_fx = Some(f);
                }
                if ui.button(t!("Lengte automatisch (één keer de animatie)", "Automatic length (one run of the animation)")).clicked() {
                    f.length = 0.0;
                    menu_fx = Some(f);
                    ui.close();
                }
                if ui.button(t!("Direct beginnen", "Start right away")).clicked() {
                    f.delay = 0.0;
                    menu_fx = Some(f);
                    ui.close();
                }
                if ui.button(t!("Geen in- en uitfaden", "No fade in or out")).clicked() {
                    f.fade_in = 0.0;
                    f.fade_out = 0.0;
                    menu_fx = Some(f);
                    ui.close();
                }
            });
            if let Some(f) = menu_fx {
                changed = Some((i, f));
                released = true;
            }
        }
        // Afspeelkop: tijd sinds de laatste druk op deze pad.
        if let Some((c, r)) = pad.grid_pos() {
            let pressed = self.editor.pad_presses[r as usize * 8 + c as usize];
            let since = now - pressed;
            if since >= 0.0 && since <= total {
                let x = to_x(since);
                p.line_segment([Pos2::new(x, ruler.top() + 2.0), Pos2::new(x, lanes.bottom())], Stroke::new(1.5, theme::ACCENT()));
                ui.ctx().request_repaint();
            }
        }
        if let Some(i) = select {
            self.editor.layer = i;
        }
        if let Some((i, nfx)) = changed
            && let Some(s) = &mut self.game.song
        {
            for g in &groups {
                if let Some(l) = s.map.groups[*g].lights.get_mut(i) {
                    // Alleen de timing; vorm en kleuren van andere pads blijven.
                    l.delay = nfx.delay;
                    l.length = nfx.length;
                    l.fade_in = nfx.fade_in;
                    l.fade_out = nfx.fade_out;
                    l.latch = nfx.latch;
                    l.freeze = nfx.freeze;
                }
            }
        }
        if released {
            self.save_map();
            self.studio_press_preview(pad, now);
        }
    }

    /// Het hoeveelste stukje van de gekozen pad nu bewerkt wordt (1 = de eerste druk).
    fn press_number(&self) -> Option<usize> {
        let (i, s) = (self.editor.press?, self.game.song.as_ref()?);
        let g = *self.selected_groups().first()?;
        s.map.presses_of(g).iter().position(|&x| x == i).map(|k| k + 1)
    }

    /// Het licht van een pad opnieuw laten zien (zonder de selectie te veranderen).
    fn studio_press_preview(&mut self, pad: crate::device::Pad, now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(g) = s.map.group_at(self.editor.page, pad) else { return };
        let group = &s.map.groups[g];
        if let Some((c, r)) = pad.grid_pos() {
            self.editor.pad_presses[r as usize * 8 + c as usize] = now;
        }
        self.editor.fx_engine.trigger_ordered(&group.lights, pad, now, 1.0, group.light_order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::fx::Shape;

    #[test]
    fn spans_follow_delay_length_and_order() {
        let mut a = LightFx::new(Shape::Glow, crate::device::Rgb::WHITE);
        a.delay = 0.5;
        a.length = 2.0;
        let mut b = a;
        b.delay = 0.25;
        b.length = 1.0;
        let together = layer_spans(&[a, b], LayerOrder::Together);
        assert_eq!(together[0], (0.5, 2.0, false));
        assert_eq!(together[1], (0.25, 1.0, false));
        let seq = layer_spans(&[a, b], LayerOrder::Sequential);
        // De tweede begint na de eerste (wacht 0,5 + duur 2,0) plus zijn eigen wachttijd.
        assert!((seq[1].0 - 2.75).abs() < 1e-6, "{:?}", seq);
        b.latch = 1;
        let latched = layer_spans(&[b], LayerOrder::Together);
        assert!(latched[0].2);
    }

    #[test]
    fn snapping_and_ticks() {
        assert!((snap(0.512, false) - 0.5).abs() < 1e-6);
        assert!((snap(0.512, true) - 0.512).abs() < 1e-6);
        assert_eq!(tick_step(2.0, 700.0), 0.25);
        assert_eq!(tick_step(30.0, 700.0), 5.0);
    }
}
