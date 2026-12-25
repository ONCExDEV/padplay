//! Licht-ontwerper: een eigen lichteffect samenstellen en als preset bewaren.
//!
//! Alles staat in uitklapbare categorieën: vorm en beweging, kleuren (een eigen lijst met zoveel
//! kleuren als je wilt, zacht of hard overlopend), timing (duur, wachten, opkomen, uitdoven),
//! helderheid (kloppen, flikkeren, neon) en kleurtoon (verzadiging, verschuiven). Links een groot
//! live voorbeeld dat je aanklikt om het effect vanaf die plek te laten beginnen; het effect is ook
//! op de echte Launchpad te zien.

use super::App;
use super::editor::{color_row, fmt_num, light_favorite_button, paint_preview};
use super::theme::{self, icon};
use crate::device::{Frame, Pad, Rgb};
use crate::lights::LightEngine;
use crate::lights::fx::{self, Direction, LightFx, MAX_STOPS, Palette, Shape, ShapeGroup, Stops};
use crate::lights::names;
use crate::lights::presets::UserPreset;
use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Vec2};

/// Kant-en-klare kleurenlijsten om mee te beginnen.
const COLOR_SETS: [(&str, &[Rgb]); 8] = [
    ("Zonsondergang", &[Rgb::new(255, 60, 0), Rgb::new(255, 0, 90), Rgb::new(140, 0, 255)]),
    ("Oceaan", &[Rgb::new(0, 40, 255), Rgb::new(0, 200, 255), Rgb::new(0, 255, 170)]),
    ("Vuur", &[Rgb::new(255, 0, 0), Rgb::new(255, 90, 0), Rgb::new(255, 200, 0), Rgb::new(255, 255, 180)]),
    ("IJs", &[Rgb::new(255, 255, 255), Rgb::new(150, 220, 255), Rgb::new(0, 120, 255)]),
    ("Neon", &[Rgb::new(255, 20, 147), Rgb::new(0, 255, 255), Rgb::new(57, 255, 20), Rgb::new(170, 0, 255)]),
    ("Bos", &[Rgb::new(0, 90, 20), Rgb::new(40, 200, 40), Rgb::new(180, 255, 60)]),
    ("Snoep", &[Rgb::new(255, 120, 200), Rgb::new(255, 240, 120), Rgb::new(120, 220, 255)]),
    ("Regenboog", &[Rgb::new(255, 0, 0), Rgb::new(255, 140, 0), Rgb::new(255, 240, 0), Rgb::new(0, 255, 60), Rgb::new(0, 160, 255), Rgb::new(60, 0, 255), Rgb::new(200, 0, 255)]),
];

pub struct Designer {
    pub fx: LightFx,
    /// Naam om onder te bewaren.
    pub name: String,
    /// Groepen (pads) waarop "Op gekozen pads zetten" werkt, en welke laag.
    pub targets: Vec<usize>,
    pub layer: usize,
    /// Waar het effect begint in het voorbeeld (kolom, rij van boven).
    pub origin: (f32, f32),
    /// Steeds opnieuw afspelen.
    pub repeat: bool,
    /// Ook op de echte Launchpad laten zien.
    pub on_device: bool,
    engine: LightEngine,
    next_play: f64,
    frame: Frame,
}

impl Designer {
    pub fn new(fx: LightFx, origin: (f32, f32), targets: Vec<usize>, layer: usize) -> Self {
        let mut engine = LightEngine::new();
        engine.settings.background = false;
        Self { fx, name: String::new(), targets, layer, origin, repeat: true, on_device: true, engine, next_play: 0.0, frame: Frame::default() }
    }

    fn play(&mut self, now: f64) {
        self.engine.clear();
        let pad = Pad::grid(self.origin.0.round().clamp(0.0, 7.0) as u8, self.origin.1.round().clamp(0.0, 7.0) as u8);
        self.engine.trigger(&self.fx, pad, now, 1.0);
        self.next_play = now + self.fx.wait() + self.fx.preview_duration() + 0.45;
    }
}

/// Een instelling: naam links, schuifje in het midden, eigen getal rechts.
#[allow(clippy::too_many_arguments)]
fn param(ui: &mut egui::Ui, label: &str, tip: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, decimals: usize, suffix: &str, log: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(150.0, 20.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), theme::MUTED());
        if !tip.is_empty() {
            ui.interact(r, ui.scope_id().with(label), Sense::hover()).on_hover_text(tip);
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(80.0);
        if ui.add(egui::Slider::new(v, range.clone()).show_value(false).logarithmic(log)).changed() {
            changed = true;
        }
        if theme::number(ui, v, range, decimals, suffix) {
            changed = true;
        }
    });
    changed
}

/// Rij met een label en een schakelaar.
pub(super) fn switch(ui: &mut egui::Ui, label: &str, tip: &str, on: &mut bool) -> bool {
    let mut changed = false;
    theme::row(ui, label, |ui| {
        changed = theme::toggle(ui, on).on_hover_text(tip).changed();
    });
    changed
}

impl App {
    /// Elk beeldje: het voorbeeld bijwerken. Geeft een beeld voor de Launchpad als de ontwerper
    /// open is en "Op de Launchpad" aan staat.
    pub(super) fn designer_frame(&mut self, now: f64) -> Option<Frame> {
        let d = self.designer.as_mut()?;
        if d.repeat && now >= d.next_play {
            d.play(now);
        }
        let mut f = Frame::default();
        d.engine.render(&mut f, now, None);
        d.frame = f.clone();
        d.on_device.then_some(f)
    }

    pub(super) fn designer_window(&mut self, ctx: &egui::Context) {
        if self.designer.is_none() {
            return;
        }
        let now = self.now();
        let screen = ctx.content_rect();
        let size = Vec2::new((screen.width() - 80.0).min(1080.0), (screen.height() - 70.0).min(760.0));
        let mut close = false;
        let mut save = false;
        let mut favorite = false;
        let mut apply = false;
        let mut load: Option<UserPreset> = None;
        let mut delete: Option<String> = None;
        let recent = self.cfg.recent_colors.clone();
        let mine = self.cfg.user_presets.clone();
        let has_targets = self.designer.as_ref().is_some_and(|d| !d.targets.is_empty());
        let frame = egui::Frame::new().fill(theme::PANEL()).corner_radius(CornerRadius::same(theme::PANEL_RADIUS)).inner_margin(Margin::same(24)).shadow(egui::epaint::Shadow {
            offset: [0, 16],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(140),
        });
        // Donkere laag achter het venster.
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("designer_dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        egui::Window::new(t!("Licht-ontwerper", "Light designer"))
            .id(egui::Id::unique("designer_window"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(frame)
            .show(ctx, |ui| {
                let Some(d) = self.designer.as_mut() else { return };
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                // ---- Kop ----
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PALETTE).size(20.0).color(theme::ACCENT()));
                    ui.vertical(|ui| {
                        ui.label(theme::title(t!("Licht-ontwerper", "Light designer")));
                        ui.label(theme::dim(d.fx.summary()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, t!("Sluiten (Esc)", "Close (Esc)")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(14.0);
                let body_h = ui.available_height();
                ui.horizontal_top(|ui| {
                    // ---- Links: voorbeeld, bewaren, mijn presets ----
                    let left_w = 360.0;
                    ui.vertical(|ui| {
                        ui.set_width(left_w);
                        ui.set_max_height(body_h);
                        preview_grid(ui, d, left_w, now);
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if theme::button(ui, icon::PLAY, t!("Afspelen", "Play")).clicked() {
                                d.play(now);
                            }
                            ui.add_space(6.0);
                            ui.label(theme::small_label(t!("Herhalen", "Repeat")));
                            theme::toggle(ui, &mut d.repeat);
                            ui.add_space(6.0);
                            ui.label(theme::small_label(t!("Op Launchpad", "On Launchpad")));
                            theme::toggle(ui, &mut d.on_device).on_hover_text(t!("Het effect ook op je echte Launchpad laten zien", "Show the effect on your real Launchpad too"));
                        });
                        ui.label(theme::small_label(t!("Klik op een pad in het voorbeeld om het effect daar te laten beginnen", "Click a pad in the preview to start the effect there")));
                        ui.add_space(12.0);
                        theme::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(theme::overline(t!("Bewaren als preset", "Save as a preset")));
                            ui.add_space(4.0);
                            ui.add(egui::TextEdit::singleline(&mut d.name).hint_text(t!("Naam van je preset", "Name of your preset")).desired_width(ui.available_width()));
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let name = d.name.trim().to_string();
                                let exists = mine.iter().any(|u| u.name == name);
                                ui.add_enabled_ui(!name.is_empty(), |ui| {
                                    if theme::primary_button(ui, icon::SAVE, if exists { t!("Bijwerken", "Update") } else { t!("Bewaren", "Save") }).clicked() {
                                        save = true;
                                    }
                                });
                                ui.add_enabled_ui(has_targets, |ui| {
                                    if theme::button(ui, icon::CHECK, t!("Op pads zetten", "Put on pads"))
                                        .on_hover_text(t!("Dit effect op de pads die je in de Studio gekozen had", "Put this effect on the pads you had selected in the Studio"))
                                        .clicked()
                                    {
                                        apply = true;
                                    }
                                });
                            });
                            favorite = light_favorite_button(ui, self.cfg.is_light_favorite(std::slice::from_ref(&d.fx), Default::default()));
                        });
                        ui.add_space(12.0);
                        ui.label(theme::overline(t!("Mijn presets", "My presets")));
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().id_salt("designer_mine").auto_shrink([false, false]).show(ui, |ui| {
                            if mine.is_empty() {
                                ui.label(theme::small_label(t!("Nog geen eigen presets. Bewaar er hierboven een.", "No presets of your own yet. Save one above.")));
                            }
                            for u in &mine {
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
                                let sel = u.name == d.name.trim();
                                let p = ui.painter();
                                if sel || resp.hovered() {
                                    p.rect_filled(rect, CornerRadius::same(10), if sel { theme::PRESSED() } else { theme::HOVER() });
                                }
                                let pr = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::splat(32.0));
                                paint_preview(p, pr, &u.fx, (3.5, 3.5), now, crate::util::fnv1a(u.name.as_bytes()));
                                p.text(rect.left_center() + Vec2::new(50.0, 0.0), egui::Align2::LEFT_CENTER, &u.name, egui::FontId::new(13.5, theme::semibold()), theme::TEXT());
                                let del = Rect::from_center_size(rect.right_center() - Vec2::new(18.0, 0.0), Vec2::splat(26.0));
                                let over_del = resp.hover_pos().is_some_and(|q| del.contains(q));
                                if resp.hovered() {
                                    p.text(del.center(), egui::Align2::CENTER_CENTER, icon::DELETE, egui::FontId::proportional(13.0), if over_del { theme::BAD } else { theme::MUTED() });
                                }
                                if resp.clicked() {
                                    if over_del {
                                        delete = Some(u.name.clone());
                                    } else {
                                        load = Some(u.clone());
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(24.0);
                    // ---- Rechts: alle instellingen in categorieën ----
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().id_salt("designer_params").max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_width(ui.available_width() - 8.0);
                            let before = d.fx;
                            settings(ui, &mut d.fx, &recent);
                            if d.fx != before {
                                if d.fx.shape != before.shape
                                    || d.fx.palette != before.palette
                                    || d.fx.direction != before.direction
                                    || d.fx.delay != before.delay
                                    || d.fx.latch != before.latch
                                    || d.fx.length != before.length
                                    || d.fx.speed != before.speed
                                    || d.fx.fade_in != before.fade_in
                                    || d.fx.fade_out != before.fade_out
                                {
                                    d.play(now);
                                } else {
                                    // Schuifjes en kleuren: het lopende effect meteen bijwerken.
                                    let fx = d.fx;
                                    d.engine.retune_all(&fx);
                                }
                            }
                        });
                    });
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(u) = load
            && let Some(d) = self.designer.as_mut()
        {
            d.fx = u.fx;
            d.name = u.name;
            d.play(now);
        }
        if let Some(n) = delete {
            self.cfg.user_presets.retain(|u| u.name != n);
            self.toast_info(tf!("Preset '{n}' verwijderd", "Preset '{n}' deleted"));
        }
        if favorite && let Some(d) = &self.designer {
            let label = if d.name.trim().is_empty() { format!("{} · {}×", names::shape(&d.fx), fmt_num(d.fx.speed)) } else { d.name.trim().to_owned() };
            self.toggle_light_favorite(&label, vec![d.fx], Default::default());
        }
        if save && let Some(d) = &self.designer {
            let name = d.name.trim().to_string();
            let p = UserPreset { name: name.clone(), fx: d.fx };
            match self.cfg.user_presets.iter_mut().find(|u| u.name == name) {
                Some(u) => *u = p,
                None => self.cfg.user_presets.push(p),
            }
            self.toast_good(tf!("Preset '{name}' bewaard · je vindt hem bij 'Van mij'", "Preset '{name}' saved · you will find it under 'Mine'"));
        }
        if apply && let Some(d) = &self.designer {
            let (fx, layer, targets) = (d.fx, d.layer, d.targets.clone());
            self.studio_undoable(|a| {
                if let Some(s) = a.game.song.as_mut() {
                    for &g in &targets {
                        let Some(grp) = s.map.groups.get_mut(g) else { continue };
                        if layer < grp.lights.len() {
                            grp.lights[layer] = fx;
                        } else {
                            grp.lights.push(fx);
                        }
                    }
                }
                a.save_map();
            });
            let n = targets.len();
            self.toast_good(tf!("Effect op {} gezet", "Effect put on {}", crate::i18n::count(n, "pad", "pads")));
        }
        if close {
            self.designer = None;
        }
    }
}

/// Groot 8×8-voorbeeld; klikken = vanaf die pad beginnen.
fn preview_grid(ui: &mut egui::Ui, d: &mut Designer, w: f32, now: f64) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(w), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(18), theme::DEVICE());
    let inner = rect.shrink(16.0);
    let cell = inner.width() / 8.0;
    let gap = 5.0;
    for r in 0..8u8 {
        for c in 0..8u8 {
            let col = d.frame.get(Pad::grid(c, r));
            let fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            let rr = Rect::from_min_size(inner.min + Vec2::new(c as f32 * cell + gap / 2.0, r as f32 * cell + gap / 2.0), Vec2::splat(cell - gap));
            p.rect_filled(rr, CornerRadius::same(6), fill);
        }
    }
    // Waar het begint.
    let o = inner.min + Vec2::new((d.origin.0 + 0.5) * cell, (d.origin.1 + 0.5) * cell);
    p.circle_stroke(o, cell * 0.38, Stroke::new(1.5, Color32::from_white_alpha(110)));
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let c = ((pos.x - inner.left()) / cell).floor().clamp(0.0, 7.0);
        let r = ((pos.y - inner.top()) / cell).floor().clamp(0.0, 7.0);
        d.origin = (c, r);
        d.play(now);
    }
}

/// Alle instellingen van een effect, in uitklapbare categorieën.
fn settings(ui: &mut egui::Ui, fx: &mut LightFx, recent: &[Rgb]) {
    // ---- Vorm ----
    theme::fold(ui, "dz_shape", t!("Vorm", "Shape"), &names::shape(fx), true, |ui| {
        for group in ShapeGroup::ALL {
            ui.label(theme::overline(group.name()));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for sh in Shape::ALL.iter().filter(|s| s.group() == group) {
                    if theme::pill(ui, &names::shown(sh.name()), fx.shape == *sh).clicked() {
                        fx.shape = *sh;
                        fx.pattern = 0;
                    }
                }
            });
            ui.add_space(4.0);
        }
    });
    ui.add_space(8.0);

    // ---- Beweging ----
    theme::fold(ui, "dz_motion", t!("Beweging", "Movement"), &names::direction(fx.direction), true, |ui| {
        ui.add_enabled_ui(fx.shape.uses_direction(), |ui| {
            ui.horizontal(|ui| {
                egui::Grid::new("dz_dir").spacing(Vec2::new(4.0, 4.0)).show(ui, |ui| {
                    use Direction::*;
                    for row in [[UpLeft, Up, UpRight], [Left, Auto, Right], [DownLeft, Down, DownRight], [Horizontal, Vertical, Outward]] {
                        for dd in row {
                            if theme::icon_button_sized(ui, dd.arrow(), &names::direction(dd), 32.0, fx.direction == dd).clicked() {
                                fx.direction = dd;
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(theme::strong(names::direction(fx.direction)));
                    if !fx.shape.uses_direction() {
                        ui.label(theme::small_label(t!("Deze vorm heeft geen richting", "This shape has no direction")));
                    }
                });
            });
        });
        ui.add_space(4.0);
        param(ui, t!("Snelheid", "Speed"), t!("Hoe snel de animatie gaat", "How fast the animation runs"), &mut fx.speed, 0.1..=5.0, 2, "×", true);
        param(ui, t!("Grootte", "Size"), t!("Dikte, straal of hoeveelheid", "Thickness, radius or amount"), &mut fx.size, 0.3..=4.0, 2, "", false);
    });
    ui.add_space(8.0);

    // ---- Kleuren ----
    theme::fold(ui, "dz_colors", t!("Kleuren", "Colours"), fx.palette.name(), true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for pl in Palette::ALL {
                if theme::pill(ui, pl.name(), fx.palette == pl).clicked() {
                    if pl.uses_stops() && fx.stops.n < 2 {
                        fx.stops = Stops::from_slice(&[fx.color, fx.color2]);
                    }
                    fx.palette = pl;
                }
            }
        });
        ui.add_space(6.0);
        if fx.palette.uses_stops() {
            stops_editor(ui, fx, recent);
        } else if fx.palette != Palette::Random {
            let label = match fx.palette {
                Palette::Gradient => t!("Van", "From"),
                Palette::Rainbow | Palette::RainbowFlow | Palette::Cycle => t!("Startkleur", "Start colour"),
                _ => t!("Kleur", "Colour"),
            };
            ui.label(theme::small_label(label));
            color_row(ui, &mut fx.color, recent);
            if fx.palette.uses_second_color() {
                ui.label(theme::small_label(t!("Naar", "To")));
                color_row(ui, &mut fx.color2, recent);
            }
        }
        if matches!(fx.palette, Palette::RainbowFlow | Palette::MultiFlow | Palette::MultiFade) {
            param(ui, t!("Kleursnelheid", "Colour speed"), t!("Hoe snel de kleuren stromen of overlopen", "How fast the colours flow or blend"), &mut fx.color_speed, 0.05..=8.0, 2, "×", true);
        }
    });
    ui.add_space(8.0);

    // ---- Timing ----
    let dur = if fx.latched() {
        tf!("blijft · groep {}", "stays · group {}", fx.latch)
    } else if fx.held {
        t!("zolang ingedrukt", "while held").into()
    } else if fx.length > 0.0 {
        format!("{} s", fmt_num(fx.length))
    } else {
        "normaal".into()
    };
    theme::fold(ui, "dz_timing", "Timing", &dur, true, |ui| {
        ui.label(theme::overline(t!("Blijven", "Stays on")));
        super::editor::stay_picker(ui, fx, (3.0, 3.0));
        ui.add_space(4.0);
        param(ui, t!("Wachten", "Delay"), t!("Pas na zoveel seconden beginnen", "Only start after this many seconds"), &mut fx.delay, 0.0..=fx::MAX_TIMING, 2, " s", false);
        param(ui, t!("Opkomen", "Fade in"), t!("Rustig feller worden aan het begin", "Gently get brighter at the start"), &mut fx.fade_in, 0.0..=fx::MAX_TIMING, 2, " s", false);
        param(
            ui,
            t!("Uitdoven", "Fade out"),
            t!("Rustig donkerder worden aan het eind, of wanneer een volgende pad het overneemt", "Gently get darker at the end, or when a next pad takes over"),
            &mut fx.fade_out,
            0.0..=fx::MAX_TIMING,
            2,
            " s",
            false,
        );
        ui.add_space(4.0);
        ui.label(theme::overline(t!("Vanaf", "Starts from")));
        super::editor::anchor_picker(ui, fx, None);
    });
    ui.add_space(8.0);

    // ---- Helderheid ----
    theme::fold(ui, "dz_bright", t!("Helderheid", "Brightness"), &format!("{:.0}%", fx.brightness * 100.0), true, |ui| {
        let mut pct = fx.brightness * 100.0;
        if param(ui, t!("Helderheid", "Brightness"), "", &mut pct, 5.0..=100.0, 0, " %", false) {
            fx.brightness = pct / 100.0;
        }
        param(
            ui,
            t!("Kloppen", "Pulse"),
            t!("Hoe vaak per seconde de helderheid op en neer gaat (0 = uit)", "How often per second the brightness goes up and down (0 = off)"),
            &mut fx.pulse_rate,
            0.0..=16.0,
            2,
            " ×/s",
            false,
        );
        if fx.pulse_rate > 0.0 {
            let mut depth = fx.pulse_depth * 100.0;
            if param(ui, t!("Diepte kloppen", "Pulse depth"), t!("Hoe donker het tussen de klopjes wordt", "How dark it gets between pulses"), &mut depth, 0.0..=100.0, 0, " %", false) {
                fx.pulse_depth = depth / 100.0;
            }
        }
        let mut fl = fx.flicker * 100.0;
        if param(
            ui,
            t!("Flikkeren", "Flicker"),
            t!("Willekeurig flikkeren per pad, zoals een kaars of kapotte lamp", "Random flicker per pad, like a candle or a broken lamp"),
            &mut fl,
            0.0..=100.0,
            0,
            " %",
            false,
        ) {
            fx.flicker = fl / 100.0;
        }
        switch(ui, "Neon", t!("Felle, verzadigde kleur met een witte kern en een bredere gloed", "Bright, saturated colour with a white core and a wider glow"), &mut fx.neon);
    });
    ui.add_space(8.0);

    // ---- Kleurtoon ----
    theme::fold(ui, "dz_tone", t!("Kleurtoon", "Hue"), "", false, |ui| {
        let mut sat = fx.saturation * 100.0;
        if param(ui, t!("Verzadiging", "Saturation"), t!("0 % = grijs/wit, 100 % = volle kleur", "0 % = grey/white, 100 % = full colour"), &mut sat, 0.0..=100.0, 0, " %", false) {
            fx.saturation = sat / 100.0;
        }
        param(
            ui,
            t!("Kleur verschuiven", "Shift colour"),
            t!("Graden over de kleurencirkel per seconde (negatief = andersom)", "Degrees around the colour wheel per second (negative = the other way)"),
            &mut fx.hue_drift,
            -360.0..=360.0,
            0,
            " °/s",
            false,
        );
    });
    ui.add_space(8.0);

    // ---- Opnieuw ----
    ui.horizontal(|ui| {
        if theme::button(ui, icon::UNDO, t!("Alles terug naar standaard", "Back to the defaults"))
            .on_hover_text(t!("Vorm en kleur blijven, de rest gaat terug", "Shape and colour stay, the rest is reset"))
            .clicked()
        {
            let keep = (fx.shape, fx.palette, fx.color, fx.color2, fx.stops);
            *fx = LightFx { shape: keep.0, palette: keep.1, color: keep.2, color2: keep.3, stops: keep.4, ..LightFx::default() };
        }
    });
}

/// De eigen kleurenlijst: elke kleur aanpassen, verschuiven of weghalen, en kleuren toevoegen.
fn stops_editor(ui: &mut egui::Ui, fx: &mut LightFx, recent: &[Rgb]) {
    let mut list = fx.color_list();
    color_list_editor(ui, &mut list, &mut fx.hard, recent);
    fx.stops = list;
}

/// Een kleurenlijst bewerken (ook gebruikt voor het randlicht).
pub(super) fn color_list_editor(ui: &mut egui::Ui, stops: &mut Stops, hard: &mut bool, recent: &[Rgb]) {
    gradient_bar(ui, stops, *hard);
    ui.add_space(6.0);
    color_list_rows(ui, stops, hard, recent);
}

/// Voorbeeldbalk van het hele verloop.
pub(super) fn gradient_bar(ui: &mut egui::Ui, list: &Stops, hard: bool) {
    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let steps = 48;
    for i in 0..steps {
        let u = i as f32 / (steps - 1) as f32;
        let x0 = bar.left() + bar.width() * i as f32 / steps as f32;
        let x1 = bar.left() + bar.width() * (i + 1) as f32 / steps as f32;
        let r = Rect::from_min_max(egui::pos2(x0, bar.top()), egui::pos2(x1 + 0.5, bar.bottom()));
        let round = CornerRadius { nw: if i == 0 { 6 } else { 0 }, sw: if i == 0 { 6 } else { 0 }, ne: if i + 1 == steps { 6 } else { 0 }, se: if i + 1 == steps { 6 } else { 0 } };
        ui.painter().rect_filled(if i + 1 == steps { r.with_max_x(bar.right()) } else { r }, round, theme::led(list.sample(u, hard)));
    }
    ui.painter().rect_stroke(bar, CornerRadius::same(6), Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
}

/// De kleuren zelf: aanklikken, volgorde, weghalen, toevoegen en kant-en-klare lijsten.
pub(super) fn color_list_rows(ui: &mut egui::Ui, stops: &mut Stops, hard: &mut bool, recent: &[Rgb]) {
    let mut list = *stops;
    let n = list.n as usize;
    let mut remove = None;
    let mut swap = None;
    for (i, color) in list.colors.iter_mut().enumerate().take(n) {
        ui.horizontal(|ui| {
            ui.label(theme::small_label(format!("{:>2}", i + 1)));
            if let Some(c) = super::editor::custom_color_button(ui, *color, true) {
                *color = c;
            }
            ui.label(RichText::new(color.to_hex()).size(12.0).color(theme::FAINT()).monospace());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(n > 2, |ui| {
                    if theme::icon_button_sized(ui, icon::DELETE, t!("Kleur weghalen", "Remove colour"), 26.0, false).clicked() {
                        remove = Some(i);
                    }
                });
                ui.add_enabled_ui(i + 1 < n, |ui| {
                    if theme::icon_button_sized(ui, icon::DOWN, t!("Naar achteren", "Move back"), 26.0, false).clicked() {
                        swap = Some((i, i + 1));
                    }
                });
                ui.add_enabled_ui(i > 0, |ui| {
                    if theme::icon_button_sized(ui, icon::UP, t!("Naar voren", "Move forward"), 26.0, false).clicked() {
                        swap = Some((i, i - 1));
                    }
                });
            });
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    if let Some((a, b)) = swap {
        list.swap(a, b);
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui((list.n as usize) < MAX_STOPS, |ui| {
            if theme::button(ui, icon::ADD, t!("Kleur toevoegen", "Add colour")).on_hover_text(tf!("Tot {MAX_STOPS} kleuren", "Up to {MAX_STOPS} colours")).clicked() {
                let last = list.as_slice().last().copied().unwrap_or(Rgb::WHITE);
                list.push(Rgb::hsv(fx::hue_of(last) + 0.12, 1.0, 1.0));
            }
        });
        if theme::button(ui, icon::SYNC, t!("Omdraaien", "Reverse")).clicked() {
            let mut v: Vec<Rgb> = list.as_slice().to_vec();
            v.reverse();
            list = Stops::from_slice(&v);
        }
    });
    ui.add_space(4.0);
    ui.label(theme::small_label(t!("Snel een kleurenlijst", "Quick colour list")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (name, cols) in COLOR_SETS {
            if theme::pill(ui, &names::shown(name), false).clicked() {
                list = Stops::from_slice(cols);
            }
        }
    });
    if !recent.is_empty() {
        ui.label(theme::small_label(t!("Recente kleur toevoegen", "Add recent colour")));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for c in recent.iter().take(12) {
                if theme::swatch(ui, theme::led(*c), false, 20.0).on_hover_text(c.to_hex()).clicked() {
                    list.push(*c);
                }
            }
        });
    }
    ui.add_space(4.0);
    switch(
        ui,
        t!("Harde overgangen", "Hard transitions"),
        t!("Aan: vlakken van elke kleur. Uit: zacht overlopen van kleur naar kleur.", "On: blocks of each colour. Off: blend softly from colour to colour."),
        hard,
    );
    *stops = list;
}
