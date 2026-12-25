//! Virtuele Launchpad op het scherm: toont precies wat de echte laat zien (of de aanwijzingen),
//! en is met de muis te bespelen.
//!
//! Getekend als een Launchpad Mini MK3: 64 pads, de bovenrij met pijlen en Session/Drums/Keys/User,
//! de rechterkolom met pijltjes en Stop Solo Mute, en het logo rechtsboven. De randknoppen lichten
//! zoals op het apparaat: niet het hele vlak, maar de rand en de opdruk.

use super::theme;
use crate::device::{Frame, Pad, PadKind, Rgb};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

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
    /// Geselecteerde pads en randknoppen (Studio).
    pub selected: &'a [Pad],
    /// Tekst in de pads (editor: nummer van het stukje).
    pub pad_text: Option<&'a dyn Fn(Pad) -> Option<String>>,
    /// Naam onderin de pad, afgekapt als hij niet past.
    pub pad_name: Option<&'a dyn Fn(Pad) -> Option<String>>,
    /// Pad waar iets op losgelaten kan worden (slepen van een preset).
    pub drop_target: Option<Pad>,
    /// Vakken met pads die bij elkaar horen (linksonder, rechtsboven): daar komt een lijn omheen.
    pub groups: &'a [(Pad, Pad)],
    /// Podium: zwarte behuizing, rustige opdruk en felle, verzadigde kleuren met een gloed.
    pub stage: bool,
}

/// Kleuren van het apparaat op het scherm.
#[derive(Clone, Copy)]
struct Look {
    led: fn(Rgb) -> Color32,
    body: Color32,
    pad: Color32,
    rim: Color32,
    ink: Color32,
    label: Color32,
    stage: bool,
}

impl Look {
    fn new(stage: bool) -> Self {
        if stage {
            Self {
                led: theme::led_vivid,
                body: Color32::from_rgb(9, 9, 11),
                pad: Color32::from_rgb(27, 28, 32),
                rim: Color32::from_rgb(38, 39, 44),
                ink: Color32::from_rgb(84, 86, 94),
                label: Color32::from_rgb(64, 66, 72),
                stage,
            }
        } else {
            Self {
                led: theme::led,
                body: theme::DEVICE(),
                pad: theme::DEVICE_PAD,
                rim: Color32::from_rgb(56, 58, 65),
                ink: Color32::from_rgb(146, 149, 158),
                label: Color32::from_rgb(96, 98, 106),
                stage,
            }
        }
    }
}

impl Look {
    /// Kleur van een brandende pad. Op het Podium komt het licht bovenop de pad zelf, zodat een
    /// zwak lampje nooit donkerder lijkt dan een pad die uit is.
    fn lit(&self, c: Rgb) -> Color32 {
        let led = (self.led)(c);
        if !self.stage {
            return led;
        }
        let rest = 1.0 - f32::from(led.r().max(led.g()).max(led.b())) / 255.0;
        let f = |l: u8, p: u8| (f32::from(l) + f32::from(p) * rest).round().min(255.0) as u8;
        Color32::from_rgb(f(led.r(), self.pad.r()), f(led.g(), self.pad.g()), f(led.b(), self.pad.b()))
    }
}

/// Tekstkleur die leesbaar is op `fill`: donker op een felle pad, wit op een donkere.
fn ink_on(fill: Color32) -> Color32 {
    let v = |c: u8, k: f32| (f32::from(c) / 255.0).powf(2.2) * k;
    let light = v(fill.r(), 0.213) + v(fill.g(), 0.715) + v(fill.b(), 0.072);
    if light > 0.22 { Color32::from_black_alpha(215) } else { Color32::from_white_alpha(235) }
}

/// Hoekstraal van de pads en randknoppen bij deze celgrootte.
fn pad_radius(cell: f32) -> u8 {
    (cell * 0.13).round() as u8
}

/// Licht dat bij wat eronder ligt wordt opgeteld (zoals echt licht), `k` = sterkte.
fn additive(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}

/// Gloed van een brandend lampje over zijn omgeving en een iets lichtere kern.
fn bloom(painter: &Painter, r: Rect, c: Color32, cell: f32, core: bool) {
    let round = CornerRadius::same((cell * 0.2) as u8);
    painter.add(egui::epaint::RectShape::filled(r.expand(cell * 0.16), round, additive(c, 0.30)).with_blur_width(cell * 0.5));
    painter.add(egui::epaint::RectShape::filled(r.expand(cell * 0.30), round, additive(c, 0.10)).with_blur_width(cell * 1.0));
    if core {
        // Wit zo sterk als het lampje zelf, anders wordt een zwak rood lampje roze.
        let light = c.lerp_to_gamma(Color32::from_gray(c.r().max(c.g()).max(c.b())), 0.35);
        painter.add(egui::epaint::RectShape::filled(r.shrink(cell * 0.17), round, additive(light, 0.20)).with_blur_width(cell * 0.2));
    }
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

/// Het logo rechtsboven (geeft ook licht, maar is geen knop).
pub const LOGO: Pad = Pad::new(9, 9);

/// Wat er op een randknop gedrukt staat, zoals op de Mini MK3.
#[derive(Clone, Copy)]
enum Print {
    Arrow(Vec2),
    Text(&'static str),
    Chevron,
    Lines(&'static [&'static str]),
}

fn print_of(p: Pad) -> Option<Print> {
    if let Some(i) = p.top_index() {
        return Some(match i {
            0 => Print::Arrow(vec2(0.0, -1.0)),
            1 => Print::Arrow(vec2(0.0, 1.0)),
            2 => Print::Arrow(vec2(-1.0, 0.0)),
            3 => Print::Arrow(vec2(1.0, 0.0)),
            4 => Print::Text("Session"),
            5 => Print::Text("Drums"),
            6 => Print::Text("Keys"),
            _ => Print::Text("User"),
        });
    }
    match p.right_index() {
        Some(7) => Some(Print::Lines(&["Stop", "Solo", "Mute"])),
        Some(_) => Some(Print::Chevron),
        None => None,
    }
}

/// Naam van een randknop zoals hij op het apparaat heet.
pub fn edge_name(p: Pad) -> String {
    if p == LOGO {
        return "Logo".into();
    }
    if let Some(i) = p.top_index() {
        let name = match i {
            0 => t!("Pijl omhoog", "Up arrow"),
            1 => t!("Pijl omlaag", "Down arrow"),
            2 => t!("Pijl links", "Left arrow"),
            3 => t!("Pijl rechts", "Right arrow"),
            _ => ["Session", "Drums", "Keys", "User"][usize::from(i.min(7)) - 4],
        };
        return name.into();
    }
    match p.right_index() {
        Some(7) => "Stop Solo Mute".into(),
        Some(i) => tf!("Rechts {}", "Right {}", i + 1),
        None => pad_name(p),
    }
}

/// Maten van de behuizing: binnenvlak en celgrootte.
struct Layout {
    origin: Pos2,
    cell: f32,
}

impl Layout {
    fn new(rect: Rect) -> Self {
        let side = rect.width() * 0.045;
        // Bovenaan iets meer ruimte voor het woord "Custom".
        let top = rect.height() * 0.07;
        let inner = Rect::from_min_max(pos2(rect.left() + side, rect.top() + top), pos2(rect.right() - side, rect.bottom() - side));
        let cell = (inner.width() / 9.0).min(inner.height() / 9.0);
        let origin = pos2(inner.center().x - cell * 4.5, inner.top());
        Self { origin, cell }
    }

    fn cell_rect(&self, pad: Pad) -> Rect {
        // Kolom 0..8 = x 1..9, rij 0 = bovenrij (y=9).
        let col = pad.x as f32 - 1.0;
        let row = 9.0 - pad.y as f32;
        let gap = self.cell * 0.12;
        Rect::from_min_size(pos2(self.origin.x + col * self.cell + gap / 2.0, self.origin.y + row * self.cell + gap / 2.0), Vec2::splat(self.cell - gap))
    }

    /// Het vlak dat je ziet en aanklikt: randknoppen zijn iets kleiner dan de pads.
    fn button_rect(&self, pad: Pad) -> Rect {
        let r = self.cell_rect(pad);
        if pad.kind() == PadKind::Grid { r } else { r.shrink(self.cell * 0.05) }
    }
}

/// De pad onder dit punt, als de Launchpad in `rect` getekend is.
pub fn grid_pad_at(rect: Rect, pos: Pos2) -> Option<Pad> {
    let lay = Layout::new(rect);
    Pad::all_grid().find(|p| lay.cell_rect(*p).contains(pos))
}

/// Midden van een pad als de Launchpad in `rect` getekend is.
pub fn pad_center(rect: Rect, pad: Pad) -> Pos2 {
    Layout::new(rect).cell_rect(pad).center()
}

fn all_pads() -> impl Iterator<Item = Pad> {
    let grid = Pad::all_grid();
    let top = (0..8u8).map(Pad::top);
    let right = (0..8u8).map(Pad::right);
    grid.chain(top).chain(right).chain(std::iter::once(LOGO))
}

pub fn launchpad(ui: &mut egui::Ui, frame: &Frame, size: f32, state: &mut PadState, opts: &PadOptions) -> PadResponse {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(24.0));
    let mut out = PadResponse::default();
    // Behuizing: donker, rond, met een zachte schaduw en een dun lichtrandje.
    let radius_body = CornerRadius::same((size * 0.035).clamp(8.0, 22.0) as u8);
    let shadow = egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(40) };
    painter.add(shadow.as_shape(rect, radius_body));
    let look = Look::new(opts.stage);
    painter.rect_filled(rect, radius_body, look.body);
    painter.rect_stroke(rect, radius_body, Stroke::new(1.0, Color32::from_white_alpha(if look.stage { 8 } else { 20 })), StrokeKind::Inside);
    let lay = Layout::new(rect);
    let cell = lay.cell;

    let pointer = ui.input(|i| i.pointer.interact_pos());
    let pad_at = |p: Pos2| -> Option<Pad> { all_pads().find(|pad| lay.cell_rect(*pad).contains(p)) };
    out.hovered = pointer.filter(|p| rect.contains(*p)).and_then(pad_at);

    custom_label(&painter, &lay, rect, look.label);

    for pad in all_pads() {
        let r = lay.button_rect(pad);
        let c = frame.get(pad);
        let hovered = Some(pad) == out.hovered;
        match pad.kind() {
            PadKind::Grid => draw_pad(&painter, &lay, pad, r, c, hovered, look),
            _ if pad == LOGO => draw_logo(&painter, r, c, hovered, look),
            _ => draw_edge(&painter, r, c, hovered, print_of(pad), cell, look),
        }
        let ring = r.expand(cell * 0.03);
        let radius = CornerRadius::same(pad_radius(cell) + 2);
        if opts.selected.contains(&pad) {
            // Een donker randje ertussen, zodat de ring ook om een witte pad te zien is.
            painter.rect_stroke(ring, radius, Stroke::new(2.0, look.body), StrokeKind::Middle);
            painter.rect_stroke(ring, radius, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
        }
        if opts.drop_target == Some(pad) {
            painter.rect_stroke(ring, radius, Stroke::new(3.0, theme::ACCENT()), StrokeKind::Outside);
        }
        let ink = if c.is_off() { theme::DEVICE_TEXT } else { ink_on(look.lit(c)) };
        if let Some(f) = opts.pad_text
            && let Some(t) = f(pad)
        {
            painter.text(r.center(), Align2::CENTER_CENTER, t, FontId::new(cell * 0.24, theme::semibold()), ink);
        }
        if cell > 30.0
            && let Some(f) = opts.pad_name
            && let Some(t) = f(pad)
        {
            let font = FontId::proportional((cell * 0.19).clamp(8.5, 12.0));
            let t = super::library::fit(ui, &t, &font, r.width() - 6.0);
            painter.text(r.center_bottom() - vec2(0.0, cell * 0.07), Align2::CENTER_BOTTOM, t, font, ink);
        }
    }

    for (a, b) in opts.groups {
        let r = lay.cell_rect(*a).union(lay.cell_rect(*b)).expand(cell * 0.045);
        painter.rect_stroke(r, CornerRadius::same((cell * 0.18) as u8), Stroke::new(1.5, Color32::from_white_alpha(150)), StrokeKind::Middle);
    }

    if look.stage {
        // Na alle knoppen, zodat de gloed ook over de buren valt.
        for pad in all_pads() {
            let c = frame.get(pad);
            if !c.is_off() {
                bloom(&painter, lay.button_rect(pad), (look.led)(c), cell, pad.kind() == PadKind::Grid);
            }
        }
    }

    // Volg-stippen met naderende ring.
    for g in opts.guides {
        let r = lay.cell_rect(g.pad);
        let center = r.center();
        let p = g.progress.clamp(0.0, 1.0);
        let ring = cell * (0.48 + 1.3 * (1.0 - p));
        let alpha = (0.35 + 0.65 * p).min(1.0);
        painter.circle_stroke(center, ring, Stroke::new(2.5 + 2.0 * p, g.color.gamma_multiply(alpha)));
        painter.circle_filled(center, cell * (0.16 + 0.06 * p), g.color);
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

/// Het woordje "Custom" met een lijntje boven Drums, Keys en User.
fn custom_label(painter: &Painter, lay: &Layout, body: Rect, col: Color32) {
    let a = lay.button_rect(Pad::top(5));
    let b = lay.button_rect(Pad::top(7));
    let y = (body.top() + a.top()) / 2.0 + lay.cell * 0.02;
    let font = FontId::proportional((lay.cell * 0.13).max(8.0));
    let galley = painter.layout_no_wrap("Custom".into(), font, col);
    let w = galley.size().x;
    let cx = (a.left() + b.right()) / 2.0;
    painter.galley(pos2(cx - w / 2.0, y - galley.size().y / 2.0), galley, col);
    let stroke = Stroke::new(1.0, col.gamma_multiply(0.7));
    let pad = lay.cell * 0.08;
    painter.line_segment([pos2(a.left(), y), pos2(cx - w / 2.0 - pad, y)], stroke);
    painter.line_segment([pos2(cx + w / 2.0 + pad, y), pos2(b.right(), y)], stroke);
}

/// Een van de 64 pads: vol licht. De vier middelste pads hebben een schuin hoekje naar het midden.
fn draw_pad(painter: &Painter, lay: &Layout, pad: Pad, r: Rect, c: Rgb, hovered: bool, look: Look) {
    let radius = CornerRadius::same(pad_radius(lay.cell));
    let lit = !c.is_off();
    let fill = if lit {
        look.lit(c)
    } else if hovered {
        look.pad.lerp_to_gamma(Color32::WHITE, 0.08)
    } else {
        look.pad
    };
    if lit && !look.stage {
        // Zachte gloed om een brandende pad.
        let glow = theme::led(c).gamma_multiply(0.30);
        painter.add(egui::epaint::RectShape::filled(r.expand(lay.cell * 0.03), radius, glow).with_blur_width(lay.cell * 0.14));
    }
    painter.rect_filled(r, radius, fill);
    // Dun randje: geeft een pad die uit is diepte en een brandende pad een scherpe kant.
    let edge = Color32::from_white_alpha(if look.stage {
        5
    } else if lit {
        34
    } else {
        9
    });
    painter.rect_stroke(r, radius, Stroke::new(1.0, edge), StrokeKind::Inside);
    if lit && hovered {
        painter.rect_filled(r, radius, Color32::from_white_alpha(30));
    }
    if let Some((col, row)) = pad.grid_pos()
        && (3..=4).contains(&col)
        && (3..=4).contains(&row)
    {
        // Hoek naar het midden van het apparaat schuin afgesneden.
        let s = lay.cell * 0.2;
        let (cx, sx) = if col == 3 { (r.right(), -1.0) } else { (r.left(), 1.0) };
        let (cy, sy) = if row == 3 { (r.bottom(), -1.0) } else { (r.top(), 1.0) };
        let e = 1.5;
        let pts = vec![pos2(cx - sx * e, cy - sy * e), pos2(cx + sx * s, cy - sy * e), pos2(cx - sx * e, cy + sy * s)];
        painter.add(Shape::convex_polygon(pts, look.body, Stroke::NONE));
    }
}

/// Randknop: donker vlak met een dunne rand en opdruk; als hij brandt, lichten rand en opdruk op.
fn draw_edge(painter: &Painter, r: Rect, c: Rgb, hovered: bool, print: Option<Print>, cell: f32, look: Look) {
    let radius = CornerRadius::same(pad_radius(cell));
    let lit = !c.is_off();
    let led = (look.led)(c);
    // Hoe fel (0..1): een zwak lampje geeft een zwakke gloed.
    let k = (c.max_channel() as f32 / 255.0).clamp(0.0, 1.0);
    let body = if look.stage { look.body.lerp_to_gamma(look.pad, 0.5) } else { theme::DEVICE().lerp_to_gamma(Color32::from_rgb(27, 28, 32), 0.8) };
    let mut fill = if hovered { body.lerp_to_gamma(Color32::WHITE, 0.06) } else { body };
    if lit {
        // Zachte gloed naar buiten.
        painter.add(egui::epaint::RectShape::filled(r.expand(cell * 0.02), radius, led.gamma_multiply(0.22 * (0.4 + 0.6 * k))).with_blur_width(cell * 0.14));
        fill = fill.lerp_to_gamma(led, 0.10 + 0.08 * k);
    }
    painter.rect_filled(r, radius, fill);
    // Bij een zwak lampje blijft de opdruk leesbaar (er schemert wat grijs door).
    let (rim, ink) = if lit {
        (Stroke::new((cell * 0.028).clamp(1.2, 2.0), led), led.lerp_to_gamma(Color32::WHITE, 0.25 * k).lerp_to_gamma(Color32::from_gray(150), 0.45 * (1.0 - k)))
    } else {
        (Stroke::new(1.0, look.rim), look.ink)
    };
    painter.rect_stroke(r, radius, rim, StrokeKind::Inside);
    let Some(print) = print else { return };
    let center = r.center();
    match print {
        Print::Arrow(d) => {
            let s = cell * 0.11;
            let n = vec2(-d.y, d.x);
            let tip = center + d * s;
            let pts = vec![tip, center - d * s * 0.8 + n * s, center - d * s * 0.8 - n * s];
            painter.add(Shape::convex_polygon(pts, ink, Stroke::NONE));
        }
        Print::Text(t) => {
            painter.text(center, Align2::CENTER_CENTER, t, FontId::proportional((cell * 0.15).max(7.0)), ink);
        }
        Print::Chevron => {
            let s = cell * 0.09;
            let pts = vec![center + vec2(-s * 0.55, -s), center + vec2(s * 0.55, 0.0), center + vec2(-s * 0.55, s)];
            painter.add(Shape::line(pts, Stroke::new((cell * 0.028).max(1.4), ink)));
        }
        Print::Lines(lines) => {
            let size = (cell * 0.125).max(6.5);
            let h = size * 1.12;
            for (i, t) in lines.iter().enumerate() {
                let y = center.y + (i as f32 - (lines.len() as f32 - 1.0) / 2.0) * h;
                painter.text(pos2(center.x, y), Align2::CENTER_CENTER, *t, FontId::proportional(size), ink);
            }
        }
    }
}

/// Het logo: een eenvoudig, strak vlak met een schuin merkteken. Brandt het, dan licht het vlak op
/// en wordt het teken donker (zoals de witte logo-knop op het apparaat).
fn draw_logo(painter: &Painter, r: Rect, c: Rgb, hovered: bool, look: Look) {
    let r = r.shrink(r.width() * 0.06);
    let radius = CornerRadius::same(pad_radius(r.width() * 1.2));
    let lit = !c.is_off();
    let led = (look.led)(c);
    let (fill, mark) = if lit {
        let k = (c.max_channel() as f32 / 255.0).clamp(0.0, 1.0);
        painter.rect_filled(r.expand(r.width() * 0.08), CornerRadius::same((r.width() * 0.2) as u8), led.gamma_multiply(0.18 * k));
        (led, Color32::from_rgb(16, 16, 20))
    } else {
        let (base, mark) = if look.stage { (look.body.lerp_to_gamma(look.pad, 0.5), look.ink) } else { (Color32::from_rgb(36, 37, 42), Color32::from_rgb(150, 152, 160)) };
        (if hovered { base.lerp_to_gamma(Color32::WHITE, 0.06) } else { base }, mark)
    };
    painter.rect_filled(r, radius, fill);
    // Merkteken: twee schuine balken die samen een hoekig "N"-achtig teken vormen.
    let w = r.width();
    let m = r.shrink(w * 0.24);
    let t = w * 0.12;
    let left = vec![m.left_bottom(), pos2(m.left(), m.top() + t), pos2(m.left() + t, m.top()), pos2(m.left() + t, m.bottom())];
    let right = vec![pos2(m.right() - t, m.top()), m.right_top(), pos2(m.right(), m.bottom() - t), pos2(m.right() - t, m.bottom())];
    painter.add(Shape::convex_polygon(left, mark, Stroke::NONE));
    painter.add(Shape::convex_polygon(right, mark, Stroke::NONE));
    painter.add(Shape::line(vec![pos2(m.left() + t * 0.5, m.top() + t * 0.6), pos2(m.right() - t * 0.5, m.bottom() - t * 0.6)], Stroke::new(t, mark)));
}

/// Klein label voor een pad (kolom-letter + rij-nummer), bv. "C3".
pub fn pad_name(p: Pad) -> String {
    match p.grid_pos() {
        Some((c, r)) => format!("{}{}", (b'A' + c) as char, r + 1),
        None => "-".into(),
    }
}
