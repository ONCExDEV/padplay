//! Instellingen: links in de browser de pagina's, rechts kaarten met rijen. Een rij heeft links de naam
//! met een korte uitleg en rechts de bediening, zodat alles onder elkaar op dezelfde plek staat.

use super::App;
use super::theme::{self, ThemeColors, ThemeMode, icon};
use crate::audio::engine::{BUFFER_CHOICES, GROUP_LISTEN, PlayOpts, SLOT_NONE, buffer_label};
use crate::audio::{AudioEngine, engine::output_device_names};
use crate::device::{LedColor, LinkState, ManualPorts, Model, Pad, Rgb};
use crate::game::{ButtonAction, ButtonMap, GuideColors, HintStyle, IdleStyle};
use crate::i18n::Language;
use crate::song::LayoutStyle;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    Launchpad,
    Light,
    Layout,
    Buttons,
    Play,
    Sound,
    #[default]
    Look,
    Keys,
    Extras,
    Backup,
    Data,
    Ai,
}

impl SettingsPage {
    pub(super) const ALL: [SettingsPage; 12] = [
        SettingsPage::Look,
        SettingsPage::Sound,
        SettingsPage::Keys,
        SettingsPage::Launchpad,
        SettingsPage::Light,
        SettingsPage::Layout,
        SettingsPage::Play,
        SettingsPage::Buttons,
        SettingsPage::Backup,
        SettingsPage::Data,
        SettingsPage::Extras,
        SettingsPage::Ai,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            SettingsPage::Launchpad => "Launchpad",
            SettingsPage::Buttons => t!("Knoppen", "Buttons"),
            SettingsPage::Play => t!("Spelen", "Play"),
            SettingsPage::Light => t!("Licht", "Lights"),
            SettingsPage::Layout => t!("Indeling", "Layout"),
            SettingsPage::Sound => t!("Geluid", "Sound"),
            SettingsPage::Look => t!("Weergave", "Appearance"),
            SettingsPage::Keys => t!("Sneltoetsen", "Shortcuts"),
            SettingsPage::Extras => t!("Onderdelen", "Add-ons"),
            SettingsPage::Backup => t!("Back-up", "Backup"),
            SettingsPage::Data => t!("Opslag", "Storage"),
            SettingsPage::Ai => "AI",
        }
    }

    /// Kopje in de lijst waar de pagina onder staat.
    fn heading(self) -> &'static str {
        match self {
            SettingsPage::Look | SettingsPage::Sound | SettingsPage::Keys => t!("Algemeen", "General"),
            SettingsPage::Launchpad | SettingsPage::Light | SettingsPage::Layout | SettingsPage::Play | SettingsPage::Buttons => t!("Apparaat", "Device"),
            SettingsPage::Backup | SettingsPage::Data | SettingsPage::Extras | SettingsPage::Ai => t!("Gegevens en meer", "Data and more"),
        }
    }

    /// Hoort alleen bij het onderdeel Spelen (dat standaard uit staat)?
    pub(super) fn only_play(self) -> bool {
        matches!(self, SettingsPage::Play | SettingsPage::Buttons)
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            SettingsPage::Launchpad => icon::GRID,
            SettingsPage::Buttons => icon::SLIDERS,
            SettingsPage::Play => icon::GAME,
            SettingsPage::Light => icon::BRIGHTNESS,
            SettingsPage::Layout => icon::DICE,
            SettingsPage::Sound => icon::SPEAKER,
            SettingsPage::Look => icon::PALETTE,
            SettingsPage::Keys => icon::KEYBOARD,
            SettingsPage::Extras => icon::ADD,
            SettingsPage::Backup => icon::SAVE,
            SettingsPage::Data => icon::FOLDER,
            SettingsPage::Ai => icon::BOLT,
        }
    }
}

// ---------- bouwstenen ----------

/// Ruimte links en rechts in een kaart, en de hoogte van een rij met en zonder uitleg.
const SIDE: f32 = 16.0;
const ROW_H: f32 = 48.0;
const ROW_TALL: f32 = 58.0;
/// Breder worden de instellingen niet: dan staan naam en schakelaar te ver uit elkaar.
const PAGE_W: f32 = 820.0;

fn top_id() -> egui::Id {
    egui::Id::unique("settings_group_top")
}

/// Lijn boven een rij, behalve boven de eerste van een kaart.
fn divider(ui: &egui::Ui) {
    let y = ui.cursor().top();
    let top = ui.data(|d| d.get_temp::<f32>(top_id())).unwrap_or(y);
    if y - top > 1.0 {
        let x = ui.max_rect().left() + SIDE..=ui.max_rect().right() - SIDE;
        ui.painter().hline(x, y, Stroke::new(1.0, theme::BORDER()));
    }
}

/// Eén rij: naam (met een korte uitleg eronder) links, bediening rechts. De tekst krijgt de ruimte die de
/// bediening overlaat, dus lange woorden breken af in plaats van eronder te schuiven.
pub(super) fn row(ui: &mut egui::Ui, label: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    let color = if ui.is_enabled() { theme::TEXT() } else { theme::FAINT() };
    row_colored(ui, label, help, color, control);
}

fn row_colored(ui: &mut egui::Ui, label: &str, help: &str, color: Color32, control: impl FnOnce(&mut egui::Ui)) {
    divider(ui);
    // Twee rijen mogen dezelfde naam hebben, dus telt ook de plek mee.
    let id = ui.next_auto_id().with(("settings_row", label));
    let w = ui.available_width();
    let used = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(200.0);
    let text_w = (w - 2.0 * SIDE - used - 16.0).max(110.0);
    let name = ui.painter().layout(label.to_string(), FontId::proportional(13.5), color, text_w);
    let about = (!help.is_empty()).then(|| ui.painter().layout(help.to_string(), FontId::proportional(12.0), theme::MUTED(), text_w));
    let text_h = name.size().y + about.as_ref().map_or(0.0, |a| a.size().y + 2.0);
    let h = (text_h + 22.0).max(if about.is_some() { ROW_TALL } else { ROW_H });
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut at = pos2(rect.left() + SIDE, rect.center().y - text_h / 2.0);
    let name_h = name.size().y;
    ui.painter().galley(at, name, color);
    if let Some(a) = about {
        at.y += name_h + 2.0;
        ui.painter().galley(at, a, theme::MUTED());
    }
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(SIDE, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt(id));
    right.spacing_mut().item_spacing.x = 8.0;
    right.spacing_mut().slider_width = 160.0;
    control(&mut right);
    let now = rect.right() - SIDE - right.min_rect().left();
    // De eerste keer is de breedte van de bediening nog niet bekend: meteen nog eens tekenen.
    if (now - used).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_discard("breedte van een instelling");
    }
}

/// Rij met een aan/uit-schakelaar.
pub(super) fn switch(ui: &mut egui::Ui, label: &str, help: &str, value: &mut bool) {
    row(ui, label, help, |ui| {
        theme::toggle(ui, value);
    });
}

/// Schuif met de waarde er rechts naast, op een vaste plek zodat er niets verspringt.
fn slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, text: impl Fn(f32) -> String) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(vec2(46.0, theme::CONTROL_H), Sense::hover());
    let resp = ui.add(egui::Slider::new(value, range).show_value(false));
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, text(*value), FontId::proportional(12.5), theme::MUTED());
    resp
}

/// Keuzelijst met een vaste breedte; een te lange naam wordt ingekort.
fn choose(ui: &mut egui::Ui, id: &str, text: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let text = super::library::fit(ui, text, &FontId::proportional(13.0), width - 40.0);
    theme::dropdown(ui, id, &text, width, add);
}

/// Kaart met rijen, met de naam van de groep erboven (leeg = zonder kopje).
pub(super) fn group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    if !title.is_empty() {
        heading(ui, title);
    }
    egui::Frame::new().fill(theme::RAISED()).stroke(Stroke::new(1.0, theme::BORDER())).corner_radius(CornerRadius::same(theme::CARD_RADIUS)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = ui.cursor().top();
        ui.data_mut(|d| d.insert_temp(top_id(), top));
        add(ui);
    });
    ui.add_space(24.0);
}

pub(super) fn heading(ui: &mut egui::Ui, title: &str) {
    ui.label(theme::strong(title).size(14.0));
    ui.add_space(4.0);
}

/// Regel tekst in een kaart, onder of tussen de rijen.
pub(super) fn note(ui: &mut egui::Ui, text: &str) {
    divider(ui);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(SIDE as i8, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(theme::dim(text).size(12.5)).wrap());
    });
}

/// Kop van een pagina: een vlak met een pictogram, wat er aan de hand is, en rechts de knop die daarbij hoort.
pub(super) fn hero(ui: &mut egui::Ui, icon: &str, tint: Color32, title: &str, text: &str, control: impl FnOnce(&mut egui::Ui)) {
    let id = ui.scope_id().with("settings_hero");
    egui::Frame::new().fill(theme::RAISED()).stroke(Stroke::new(1.0, theme::BORDER())).corner_radius(CornerRadius::same(theme::CARD_RADIUS)).show(ui, |ui| {
        let w = ui.available_width();
        let used = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(200.0);
        let left = SIDE + 48.0 + 14.0;
        let text_w = (w - left - used - 16.0 - SIDE).max(140.0);
        let name = ui.painter().layout(title.to_string(), FontId::new(16.0, theme::semibold()), theme::TEXT(), text_w);
        let about = ui.painter().layout(text.to_string(), FontId::proportional(13.0), theme::MUTED(), text_w);
        let text_h = name.size().y + 3.0 + about.size().y;
        let (rect, _) = ui.allocate_exact_size(vec2(w, text_h.max(48.0) + 36.0), Sense::hover());
        let tile = Rect::from_center_size(pos2(rect.left() + SIDE + 24.0, rect.center().y), Vec2::splat(48.0));
        ui.painter().rect_filled(tile, CornerRadius::same(theme::CARD_RADIUS), tint.gamma_multiply(0.16));
        ui.painter().text(tile.center(), Align2::CENTER_CENTER, icon, FontId::proportional(21.0), tint);
        let at = pos2(rect.left() + left, rect.center().y - text_h / 2.0);
        let y = name.size().y + 3.0;
        ui.painter().galley(at, name, theme::TEXT());
        ui.painter().galley(at + vec2(0.0, y), about, theme::MUTED());
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(SIDE, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt(id));
        control(&mut right);
        let now = (rect.right() - SIDE - right.min_rect().left()).max(0.0);
        if (now - used).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.ctx().request_discard("breedte van een kop");
        }
    });
    ui.add_space(24.0);
}

/// Balk met de voortgang en hoe ver het is, met een kruisje om te stoppen (van rechts naar links).
pub(super) fn progress(ui: &mut egui::Ui, frac: f32) -> bool {
    let stop = theme::icon_button_sized(ui, icon::CLOSE, t!("Stoppen", "Stop"), 28.0, false).clicked();
    let (r, _) = ui.allocate_exact_size(vec2(38.0, theme::CONTROL_H), Sense::hover());
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, format!("{:.0}%", frac * 100.0), FontId::proportional(12.5), theme::MUTED());
    theme::progress_bar(ui, 120.0, frac, theme::ACCENT());
    stop
}

/// Vraag midden in beeld met twee knoppen: `Some(true)` = doen, `Some(false)` = toch niet.
pub(super) fn confirm(ctx: &egui::Context, id: &str, title: &str, lines: &[String], yes: (&str, &str)) -> Option<bool> {
    let mut out = None;
    let resp = theme::modal(ctx, id).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add(egui::Label::new(theme::title(title)).wrap());
        for line in lines.iter().filter(|l| !l.is_empty()) {
            ui.add(egui::Label::new(theme::dim(line)).wrap());
        }
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::primary_button(ui, yes.0, yes.1).clicked() {
                out = Some(true);
            }
            if theme::button(ui, icon::CLOSE, t!("Annuleren", "Cancel")).clicked() {
                out = Some(false);
            }
        });
    });
    out.or(resp.should_close().then_some(false))
}

/// Aanloopkleur en tweede kleur van de aanwijzing: (naam, kleur, kleur als je hem aanzet).
fn guide_parts(colors: &mut GuideColors) -> [(&'static str, &mut Option<Rgb>, Rgb); 2] {
    [(t!("Aanloopkleur", "Lead-in colour"), &mut colors.approach, Rgb::CYAN), (t!("Tweede kleur vlak vóór de druk", "Second colour just before the press"), &mut colors.hit, Rgb::WHITE)]
}

fn guide_color(ui: &mut egui::Ui, value: &mut Option<Rgb>, default: Rgb) {
    let mut on = value.is_some();
    if theme::toggle(ui, &mut on).changed() {
        *value = on.then_some(default);
    }
    if let Some(c) = value {
        let mut rgb = [c.r, c.g, c.b];
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            *c = Rgb::new(rgb[0], rgb[1], rgb[2]);
        }
    }
}

/// Dezelfde keuzes in een smalle kolom (Projecten).
pub(super) fn guide_color_settings(ui: &mut egui::Ui, colors: &mut GuideColors) -> bool {
    let before = *colors;
    for (label, value, default) in guide_parts(colors) {
        theme::row(ui, label, |ui| guide_color(ui, value, default));
    }
    if colors.hit.is_some() {
        ui.add(egui::Slider::new(&mut colors.hit_ms, 30..=500).suffix(" ms"))
            .on_hover_text(t!("Hoe vroeg de overgang naar de tweede kleur begint", "How early the change to the second colour starts"));
    }
    before != *colors
}

// ---------- sneltoetsen ----------

/// Toetsen als losse dopjes: "Ctrl + K", "← / →". Wat geen toets is, staat er gewoon tussen.
fn keycaps(ui: &mut egui::Ui, keys: &str) {
    // Van rechts naar links getekend, dus achteraan beginnen.
    ui.spacing_mut().item_spacing.x = 5.0;
    let mut words: Vec<&str> = Vec::new();
    let cap = |ui: &mut egui::Ui, words: &mut Vec<&str>| {
        if words.is_empty() {
            return;
        }
        words.reverse();
        let g = ui.painter().layout_no_wrap(words.join(" "), FontId::new(12.0, theme::semibold()), theme::TEXT());
        let (r, _) = ui.allocate_exact_size(vec2((g.size().x + 16.0).max(26.0), 26.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(6), theme::BORDER_STRONG());
        let face = r.shrink(1.0).with_max_y(r.bottom() - 2.5);
        ui.painter().rect_filled(face, CornerRadius::same(5), theme::PANEL());
        ui.painter().galley(face.center() - g.size() / 2.0, g, theme::TEXT());
        words.clear();
    };
    for w in keys.split(' ').rev() {
        if matches!(w, "+" | "/" | "–") {
            cap(ui, &mut words);
            ui.label(theme::small_label(w));
        } else {
            words.push(w);
        }
    }
    cap(ui, &mut words);
}

type Shortcuts = (&'static str, Vec<(&'static str, &'static str)>);

fn shortcut_list(play: bool) -> Vec<Shortcuts> {
    let space = t!("Spatie", "Space");
    let click = t!("Ctrl + klik", "Ctrl + click");
    let drag = t!("Slepen", "Drag");
    let mut list = vec![
        (
            t!("Overal", "Anywhere"),
            vec![
                ("Ctrl + K", t!("Snel zoeken", "Quick search")),
                ("Ctrl + B", t!("Zijbalk tonen of verbergen", "Show or hide the sidebar")),
                ("Ctrl + M", t!("Geluid uit of aan", "Mute or unmute")),
                ("Ctrl + ↑ / ↓", t!("Harder of zachter", "Louder or quieter")),
                ("F1", t!("Dit overzicht", "This overview")),
            ],
        ),
        (
            t!("Muziek", "Music"),
            vec![
                (space, t!("Afspelen of pauze", "Play or pause")),
                ("← / →", t!("5 seconden terug of vooruit", "Back or forward 5 seconds")),
                ("Ctrl + ← / →", t!("Vorig of volgend liedje", "Previous or next song")),
                ("Enter", t!("Gekozen liedje afspelen", "Play the selected song")),
                (t!("Ctrl / Shift + klik", "Ctrl / Shift + click"), t!("Meer liedjes kiezen", "Select more songs")),
            ],
        ),
        (
            "Studio",
            vec![
                ("Ctrl + Z", t!("Ongedaan maken", "Undo")),
                ("Ctrl + Y", t!("Toch wel doen", "Redo")),
                ("Ctrl + C / V", t!("Stijl kopiëren of plakken", "Copy or paste a style")),
                ("Ctrl + A", t!("Alle pads op de pagina", "All pads on the page")),
                (click, t!("Meer pads kiezen", "Select more pads")),
                ("Delete", t!("Licht van gekozen pads weg", "Remove lights from selected pads")),
                ("Ctrl + Shift + S", t!("Verder in een kopie", "Continue in a copy")),
                (drag, t!("Lichteffect naar een pad", "Light effect onto a pad")),
            ],
        ),
        (
            t!("Podium", "Stage"),
            vec![
                (space, t!("Opnieuw beginnen", "Start over")),
                ("Page Up / Down", t!("Vorige of volgende cover", "Previous or next cover")),
                ("Shift + ↑ / ↓", t!("Lichten feller of zwakker", "Brighter or dimmer lights")),
                ("F11", t!("Volledig scherm", "Full screen")),
                ("Esc", t!("Terug", "Back")),
            ],
        ),
        (
            t!("Covers en projecten", "Covers and projects"),
            vec![
                ("F2", t!("Naam wijzigen", "Rename")),
                (click, t!("Meer covers kiezen", "Select more covers")),
                ("Delete", t!("Gekozen covers verwijderen", "Delete selected covers")),
                (drag, t!("Naar een map links", "Into a folder on the left")),
            ],
        ),
        (
            t!("Op de Launchpad zelf", "On the Launchpad itself"),
            vec![
                ("▲ / ▼", t!("Harder of zachter", "Louder or quieter")),
                ("◀ / ▶", t!("Vorig of volgend liedje", "Previous or next song")),
                (t!("Vijfde knop", "Fifth button"), t!("Afspelen of pauze", "Play or pause")),
            ],
        ),
    ];
    if play {
        list.push((
            t!("Spelen", "Play"),
            vec![
                (space, t!("Start of pauze", "Start or pause")),
                ("R", t!("Opnieuw beginnen", "Start over")),
                ("Esc", t!("Stoppen", "Stop")),
                ("F1 – F4", t!("Modus kiezen", "Choose a mode")),
                (t!("Letters", "Letters"), t!("Pad tikken zonder Launchpad", "Tap the pad without a Launchpad")),
            ],
        ));
    }
    list
}

/// Overzicht van alle sneltoetsen, in twee kolommen als dat past.
fn shortcuts(ui: &mut egui::Ui, play: bool) {
    let list = shortcut_list(play);
    let one = |ui: &mut egui::Ui, (title, rows): &Shortcuts| {
        group(ui, title, |ui| {
            for (keys, what) in rows {
                row(ui, what, "", |ui| keycaps(ui, keys));
            }
        });
    };
    if ui.available_width() < 760.0 {
        list.iter().for_each(|g| one(ui, g));
        return;
    }
    // Elke groep komt in de kolom die tot nu toe het kortst is.
    let mut columns: [(usize, Vec<&Shortcuts>); 2] = Default::default();
    for g in &list {
        let c = if columns[0].0 <= columns[1].0 { 0 } else { 1 };
        columns[c].0 += g.1.len() + 1;
        columns[c].1.push(g);
    }
    let w = (ui.available_width() - 20.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        for (i, (_, groups)) in columns.into_iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    groups.into_iter().for_each(|g| one(ui, g));
                });
            });
        }
    });
}

// ---------- thema's ----------

/// Een klein PadPlay in de kleuren van een thema: navigatie, een lijst en een paar pads.
fn paint_sample(p: &egui::Painter, r: Rect, mode: ThemeMode) {
    let [bg, panel, text, accent] = theme::sample(mode);
    let mix = |t: f32| panel.lerp_to_gamma(text, t);
    let round = CornerRadius::same(4);
    p.rect_filled(r, CornerRadius::same(8), bg);
    let r = r.shrink(8.0);
    // Navigatie.
    for i in 0..5 {
        let dot = Rect::from_min_size(r.min + vec2(2.0, 2.0 + 15.0 * i as f32), vec2(16.0, 9.0));
        if dot.bottom() < r.bottom() {
            p.rect_filled(dot, CornerRadius::same(3), if i == 1 { accent } else { bg.lerp_to_gamma(text, 0.22) });
        }
    }
    // Lijst met liedjes, de tweede is gekozen.
    let main = Rect::from_min_max(r.min + vec2(26.0, 0.0), r.max);
    p.rect_filled(main, CornerRadius::same(6), panel);
    let pads = (main.height() - 20.0).min(main.width() * 0.4);
    let lines = Rect::from_min_max(main.min + vec2(10.0, 10.0), pos2(main.right() - pads - 22.0, main.bottom() - 10.0));
    let step = lines.height() / 4.0;
    for i in 0..4 {
        let line = Rect::from_min_size(lines.min + vec2(0.0, step * i as f32 + step * 0.2), vec2(lines.width() * [0.62, 0.9, 0.74, 0.5][i], step * 0.5));
        p.rect_filled(line, round, if i == 1 { accent } else { mix(if i == 0 { 0.75 } else { 0.26 }) });
    }
    // Pads.
    let area = Rect::from_min_size(pos2(main.right() - pads - 10.0, main.center().y - pads / 2.0), Vec2::splat(pads));
    let cell = pads / 4.0;
    for i in 0..16 {
        let (x, y) = (i % 4, i / 4);
        let pad = Rect::from_min_size(area.min + vec2(x as f32, y as f32) * cell, Vec2::splat(cell)).shrink(1.5);
        let lit = [1, 6, 9, 11, 12].contains(&i);
        p.rect_filled(pad, CornerRadius::same(3), if lit { accent.gamma_multiply(if i % 2 == 0 { 1.0 } else { 0.55 }) } else { mix(0.14) });
    }
}

/// Kaart van een thema: het voorbeeld met de naam eronder.
fn theme_card(ui: &mut egui::Ui, mode: ThemeMode, on: bool, size: Vec2, own: &mut Vec<ThemeColors>) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, mode.name()));
    let fill = if resp.hovered() { theme::HOVER() } else { theme::RAISED() };
    let edge = if on { Stroke::new(2.0, theme::ACCENT()) } else { Stroke::new(1.0, theme::BORDER()) };
    ui.painter().rect(rect, CornerRadius::same(theme::CARD_RADIUS), fill, edge, egui::StrokeKind::Inside);
    let foot = 38.0;
    let picture = Rect::from_min_max(rect.min + Vec2::splat(10.0), pos2(rect.right() - 10.0, rect.bottom() - foot));
    paint_sample(ui.painter(), picture, mode);
    let y = rect.bottom() - foot / 2.0;
    let font = if on { FontId::new(13.0, theme::semibold()) } else { FontId::proportional(13.0) };
    ui.painter().text(pos2(rect.left() + 14.0, y), Align2::LEFT_CENTER, mode.name(), font, theme::TEXT());
    if on {
        ui.painter().text(pos2(rect.right() - 52.0, y), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(13.0), theme::ACCENT());
    }
    // Eigen kleuren: het palet in de hoek, of rechtsklikken op de kaart.
    let spot = Rect::from_center_size(pos2(rect.right() - 24.0, y), Vec2::splat(28.0));
    let brush = ui.scope_builder(egui::UiBuilder::new().max_rect(spot), |ui| theme::icon_button_sized(ui, icon::PALETTE, t!("Kleuren aanpassen", "Change colours"), 28.0, false)).inner;
    let open = brush.clicked() || resp.secondary_clicked();
    let toggle = open.then_some(egui::SetOpenCommand::Toggle);
    egui::Popup::from_response(&brush).open_memory(toggle).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| theme_colors(ui, mode, own));
    (resp.clicked() || open) && !on
}

/// De kleuren van één thema kiezen; je ziet het meteen in de hele app.
fn theme_colors(ui: &mut egui::Ui, mode: ThemeMode, own: &mut Vec<ThemeColors>) {
    use egui::ecolor::Hsva;
    ui.set_width(260.0);
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(theme::strong(tf!("Kleuren van {}", "Colours of {}", mode.name())));
    let id = egui::Id::unique(("theme_colors", mode.name()));
    let mut back: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    let tips = [t!("Knoppen, het logo en wat gekozen is", "Buttons, the logo and what is selected"), t!("Het venster; panelen en tekst gaan vanzelf mee", "The window; panels and text follow along")];
    if let Some(i) = theme::segmented(ui, &[t!("Accent", "Accent"), t!("Achtergrond", "Background")], usize::from(back), &tips) {
        back = i == 1;
        ui.data_mut(|d| d.insert_temp(id, back));
    }
    let at = own.iter().position(|c| c.theme == mode);
    let mut c = at.map_or(ThemeColors { theme: mode, accent: None, back: None }, |i| own[i]);
    let before = c;
    let slot = if back { &mut c.back } else { &mut c.accent };
    let [bg, _, _, accent] = theme::sample(mode);
    let shown = if back { bg } else { accent };
    let cur = slot.unwrap_or([shown.r(), shown.g(), shown.b()]);
    // De tint onthouden: bij zwart, wit en grijs is die niet uit de kleur zelf te halen.
    let key = id.with(back);
    let kept: Option<Hsva> = ui.data(|d| d.get_temp(key));
    let mut hsva = kept.filter(|h| h.to_srgb() == cur).unwrap_or_else(|| Hsva::from_srgb(cur));
    ui.spacing_mut().slider_width = 240.0;
    if egui::color_picker::color_picker_hsva_2d(ui, &mut hsva, egui::color_picker::Alpha::Opaque) {
        *slot = Some(hsva.to_srgb());
    }
    ui.data_mut(|d| d.insert_temp(key, hsva));
    ui.horizontal(|ui| {
        let hex = id.with(("hex", back));
        let [r, g, b] = slot.unwrap_or(cur);
        let now = format!("#{r:02X}{g:02X}{b:02X}");
        let mut text: String = ui.data(|d| d.get_temp(hex)).unwrap_or_else(|| now.clone());
        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(76.0).char_limit(7)).on_hover_text(t!("Kleurcode, zoals #C6F24E", "Colour code, like #C6F24E"));
        if field.changed()
            && let Some(rgb) = parse_hex(&text)
        {
            *slot = Some(rgb);
        }
        // Tijdens het typen blijft staan wat je typt.
        if field.has_focus() {
            ui.data_mut(|d| d.insert_temp(hex, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(hex));
        }
        if slot.is_some() && theme::button(ui, icon::UNDO, t!("Terugzetten", "Reset")).on_hover_text(t!("De kleur die bij dit thema hoort", "The colour that belongs to this theme")).clicked() {
            *slot = None;
        }
    });
    if c != before {
        own.retain(|x| x.theme != mode);
        if c.accent.is_some() || c.back.is_some() {
            own.push(c);
        }
    }
}

fn parse_hex(t: &str) -> Option<[u8; 3]> {
    let t = t.trim().trim_start_matches('#');
    let n = u32::from_str_radix(t, 16).ok().filter(|_| t.len() == 6)?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// "Zoals Windows": een brede kaart met links een halve nacht en een halve dag.
fn system_card(ui: &mut egui::Ui, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, ThemeMode::System.name()));
    let edge = if on { Stroke::new(2.0, theme::ACCENT()) } else { Stroke::new(1.0, theme::BORDER()) };
    ui.painter().rect(rect, CornerRadius::same(theme::CARD_RADIUS), if resp.hovered() { theme::HOVER() } else { theme::RAISED() }, edge, egui::StrokeKind::Inside);
    let tile = Rect::from_min_size(rect.min + Vec2::splat(12.0), vec2(64.0, 40.0));
    for (mode, half) in [(ThemeMode::Night, tile.with_max_x(tile.center().x)), (ThemeMode::Daylight, tile.with_min_x(tile.center().x))] {
        let [_, panel, text, accent] = theme::sample(mode);
        let left = mode == ThemeMode::Night;
        let (a, b) = if left { (7, 0) } else { (0, 7) };
        ui.painter().rect(half, CornerRadius { nw: a, sw: a, ne: b, se: b }, panel, Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
        let line = Rect::from_min_size(half.min + vec2(7.0, 10.0), vec2(18.0, 5.0));
        ui.painter().rect_filled(line, CornerRadius::same(2), panel.lerp_to_gamma(text, 0.6));
        ui.painter().rect_filled(line.translate(vec2(0.0, 13.0)).with_max_x(line.left() + 12.0), CornerRadius::same(2), accent);
    }
    let x = tile.right() + 14.0;
    let font = if on { FontId::new(13.5, theme::semibold()) } else { FontId::proportional(13.5) };
    ui.painter().text(pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, ThemeMode::System.name(), font, theme::TEXT());
    let about = t!("Wisselt mee tussen Nacht en Dag", "Switches between Night and Daylight");
    ui.painter().text(pos2(x, rect.center().y + 9.0), Align2::LEFT_CENTER, about, FontId::proportional(12.0), theme::MUTED());
    if on {
        ui.painter().text(pos2(rect.right() - 20.0, rect.center().y), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(13.0), theme::ACCENT());
    }
    resp.clicked() && !on
}

/// Testgeluid: drie zachte tonen omhoog (stereo).
fn test_tone(rate: u32) -> Vec<f32> {
    let rate = rate as f32;
    let note = (rate * 0.22) as usize;
    let mut out = Vec::with_capacity(note * 6);
    for hz in [523.25f32, 659.25, 783.99] {
        for i in 0..note {
            let t = i as f32 / rate;
            // Kort aanzwellen en uitsterven: geen tikken tussen de tonen.
            let env = (t * 200.0).min(1.0) * (1.0 - i as f32 / note as f32);
            let s = (t * hz * std::f32::consts::TAU).sin() * env * 0.3;
            out.extend([s, s]);
        }
    }
    out
}

impl App {
    /// De pagina's in de browser links, per onderwerp.
    pub(super) fn settings_browser(&mut self, ui: &mut egui::Ui) {
        let mut last = "";
        for p in SettingsPage::ALL.into_iter().filter(|p| self.cfg.play_tab || !p.only_play()) {
            if p.heading() != last {
                if !last.is_empty() {
                    ui.add_space(10.0);
                }
                last = p.heading();
                theme::browser_heading(ui, last);
            }
            if theme::browser_row(ui, p.icon(), p.name(), None, self.settings_page == p).clicked() {
                self.settings_page = p;
            }
        }
    }

    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        let page = self.settings_page;
        egui::ScrollArea::vertical().id_salt(("settings", page as u8)).auto_shrink([false, false]).show(ui, |ui| {
            // Een rustige kolom in het midden van het werkvlak.
            let full = ui.available_width() - 8.0;
            let w = full.min(PAGE_W);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(((full - w) / 2.0).floor());
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    self.settings_head(ui, page);
                    ui.add_space(14.0);
                    match page {
                        SettingsPage::Launchpad => self.launchpad_settings(ui),
                        SettingsPage::Buttons => self.button_settings(ui),
                        SettingsPage::Play => self.game_settings(ui),
                        SettingsPage::Layout => self.layout_settings(ui),
                        SettingsPage::Light => self.light_settings(ui),
                        SettingsPage::Sound => self.audio_settings(ui),
                        SettingsPage::Look => self.look_settings(ui),
                        SettingsPage::Keys => shortcuts(ui, self.cfg.play_tab),
                        SettingsPage::Extras => self.extras_settings(ui),
                        SettingsPage::Backup => self.backup_settings(ui),
                        SettingsPage::Data => self.storage_settings(ui),
                        SettingsPage::Ai => self.ai_settings(ui),
                    }
                });
            });
        });
    }

    /// Naam van de pagina. Is de zijbalk dicht (klein venster), dan kies je hier een andere pagina.
    fn settings_head(&mut self, ui: &mut egui::Ui, page: SettingsPage) {
        let hidden = self.cfg.browser_hidden || ui.ctx().content_rect().width() < 1000.0;
        ui.horizontal(|ui| {
            ui.set_min_height(theme::CONTROL_H);
            ui.label(theme::title(page.name()));
            if !hidden {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::dropdown(ui, "settings_page", t!("Andere pagina", "Other page"), 180.0, |ui| {
                    for p in SettingsPage::ALL.into_iter().filter(|p| self.cfg.play_tab || !p.only_play()) {
                        if ui.selectable_label(p == page, theme::icon_text(p.icon(), p.name())).clicked() {
                            self.settings_page = p;
                        }
                    }
                });
            });
        });
    }

    // ---------- Launchpad ----------

    fn launchpad_settings(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let st = self.status.state;
        let found = self.status.device.as_ref().map(|c| c.model.name());
        let trouble = found.is_none() || matches!(st, LinkState::LightsOnly | LinkState::InUse | LinkState::Interrupted | LinkState::Searching);
        let (tint, title, text) = match found {
            Some(n) if st == LinkState::Ready => (theme::GOOD, tf!("{n} is klaar", "{n} is ready"), t!("De lampjes en de knoppen werken.", "The lights and buttons work.").to_string()),
            Some(n) if !trouble => (theme::ACCENT(), n.to_string(), self.status.message.clone()),
            Some(_) => (theme::WARN, st.label().to_string(), self.status.message.clone()),
            None => (
                theme::MUTED(),
                t!("Geen Launchpad gevonden", "No Launchpad found").to_string(),
                t!("Sluit hem aan via USB, dan verschijnt hij hier vanzelf.", "Connect it over USB and it shows up here by itself.").to_string(),
            ),
        };
        hero(ui, icon::GRID, tint, &title, &text, |ui| {
            let search = t!("Zoeken", "Search");
            if if trouble { theme::primary_button(ui, icon::SYNC, search) } else { theme::button(ui, icon::SYNC, search) }.clicked() {
                self.device.rescan();
            }
        });
        if trouble {
            group(ui, t!("Zo komt hij tevoorschijn", "How to get it connected"), |ui| {
                let usb = t!("Rechtstreeks op de computer werkt het best", "Straight into the computer works best");
                row(ui, t!("1.  Sluit de USB-kabel aan", "1.  Plug in the USB cable"), usb, |_| {});
                let one = t!("Windows laat maar één programma tegelijk de Launchpad gebruiken. Sluit dus ook Ableton", "Windows lets only one app use the Launchpad at a time, so close Ableton too");
                row(ui, t!("2.  Sluit andere muziekprogramma's", "2.  Close other music apps"), one, |_| {});
                if self.cfg.manual_ports.is_none() {
                    row(ui, t!("3.  Nog niets? Wijs hem zelf aan", "3.  Still nothing? Point to it yourself"), "", |ui| {
                        if theme::button(ui, icon::SLIDERS, t!("Zelf kiezen", "Choose")).clicked() {
                            self.set_manual_ports(true);
                        }
                    });
                }
            });
        }
        group(ui, t!("Lampjes", "Lights"), |ui| {
            row(ui, t!("Helderheid", "Brightness"), t!("Op het Podium kun je dit apart bijstellen", "You can adjust this separately on Stage"), |ui| {
                slider(ui, &mut self.cfg.brightness, 0.1..=1.0, |v| format!("{:.0}%", v * 100.0));
            });
            row(ui, t!("Kleuren", "Colours"), t!("Hoe fel de lampjes zijn. Bij een keuze zie je ze even", "How strong the lights are. You see them briefly when you choose"), |ui| {
                let names: Vec<&str> = LedColor::ALL.iter().map(|c| c.name()).collect();
                let cur = LedColor::ALL.iter().position(|c| *c == self.cfg.led_color).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[t!("De kleuren zoals ze gemaakt zijn", "The colours as they were made")]) {
                    self.cfg.led_color = LedColor::ALL[i];
                    self.test_lights_until = now + 5.0;
                }
            });
            ui.add_enabled_ui(found.is_some(), |ui| {
                row(ui, t!("Testen", "Test"), t!("Alle lampjes, of een lopende tekst", "All lights, or scrolling text"), |ui| {
                    if theme::button(ui, icon::KEYBOARD, t!("Tekst", "Text")).clicked() {
                        self.device.scroll_text("PadPlay", Rgb::new(52, 211, 153), false, 6);
                    }
                    if theme::button(ui, icon::BRIGHTNESS, t!("Lampjes", "Lights")).clicked() {
                        self.test_lights_until = now + 3.0;
                    }
                });
            });
        });
        let manual = self.cfg.manual_ports.is_some();
        theme::fold(ui, "launchpad_more", t!("Meer", "More"), "", manual, |ui| {
            group(ui, "", |ui| self.port_settings(ui));
        });
    }

    fn set_manual_ports(&mut self, on: bool) {
        self.cfg.manual_ports = on.then(|| ManualPorts {
            out_name: self.status.device.as_ref().map(|c| c.out_name.clone()).or_else(|| self.status.outputs.first().cloned()).unwrap_or_default(),
            in_names: self.status.device.as_ref().map(|c| c.in_names.clone()).unwrap_or_default(),
            model: self.cfg.preferred_model,
        });
        self.device.set_manual(self.cfg.manual_ports.clone());
    }

    /// Model en MIDI-poorten: alleen nodig als automatisch niet werkt.
    fn port_settings(&mut self, ui: &mut egui::Ui) {
        let mut pref = self.cfg.preferred_model;
        let auto = t!("Automatisch", "Automatic");
        row(ui, t!("Model", "Model"), t!("Wordt normaal vanzelf herkend", "Normally detected by itself"), |ui| {
            choose(ui, "model", pref.map_or(auto, |m| m.name()), 220.0, |ui| {
                ui.selectable_value(&mut pref, None, auto);
                for m in Model::ALL {
                    ui.selectable_value(&mut pref, Some(m), m.name());
                }
            });
        });
        if pref != self.cfg.preferred_model {
            self.cfg.preferred_model = pref;
            self.device.set_preferred_model(pref);
        }
        let mut manual = self.cfg.manual_ports.is_some();
        switch(ui, t!("MIDI-poorten zelf kiezen", "Choose MIDI ports yourself"), t!("Alleen nodig als automatisch niet werkt", "Only needed when automatic does not work"), &mut manual);
        if manual != self.cfg.manual_ports.is_some() {
            self.set_manual_ports(manual);
        }
        let Some(mp) = &mut self.cfg.manual_ports else { return };
        let mut changed = false;
        let outputs = &self.status.outputs;
        row(ui, t!("Uitgang", "Output"), "", |ui| {
            let name = if mp.out_name.is_empty() { t!("Kies…", "Choose…") } else { &mp.out_name }.to_string();
            choose(ui, "midi_out", &name, 220.0, |ui| {
                if outputs.is_empty() {
                    ui.label(theme::dim(t!("Geen poorten gevonden", "No ports found")));
                }
                for o in outputs {
                    if ui.selectable_label(mp.out_name == *o, o).clicked() {
                        mp.out_name = o.clone();
                        changed = true;
                    }
                }
            });
        });
        for i in &self.status.inputs {
            let mut on = mp.in_names.contains(i);
            row(ui, &tf!("Ingang · {i}", "Input · {i}"), "", |ui| {
                if theme::toggle(ui, &mut on).changed() {
                    if on {
                        mp.in_names.push(i.clone());
                    } else {
                        mp.in_names.retain(|x| x != i);
                    }
                    changed = true;
                }
            });
        }
        if mp.model != self.cfg.preferred_model {
            mp.model = self.cfg.preferred_model;
            changed = true;
        }
        if changed {
            self.device.set_manual(Some(mp.clone()));
        }
    }

    // ---------- geluid ----------

    fn audio_settings(&mut self, ui: &mut egui::Ui) {
        let mut dev = self.cfg.audio_device.clone();
        let mut buffer = self.cfg.audio_buffer;
        let (mut refresh, mut test) = (false, false);
        if let Some(e) = &self.audio_error {
            hero(ui, icon::MUTE, theme::BAD, t!("Geen geluid", "No sound"), e.split_once(": ").map_or(e.as_str(), |x| x.1), |_| {});
        }
        group(ui, t!("Uitgang", "Output"), |ui| {
            let standard = t!("Standaard van Windows", "Windows default");
            row(ui, t!("Apparaat", "Device"), t!("Waar je PadPlay hoort", "Where you hear PadPlay"), |ui| {
                refresh = theme::icon_button_sized(ui, icon::SYNC, t!("Lijst vernieuwen", "Refresh the list"), 32.0, false).clicked();
                let w = (ui.available_width() - 200.0).clamp(180.0, 280.0);
                let name = dev.as_deref().unwrap_or(standard).to_string();
                choose(ui, "audio_dev", &name, w, |ui| {
                    ui.selectable_value(&mut dev, None, standard);
                    for d in &self.audio_devices {
                        ui.selectable_value(&mut dev, Some(d.clone()), d);
                    }
                });
            });
            row(ui, "Volume", "", |ui| {
                let (old, muted) = (self.cfg.volume, self.cfg.muted);
                slider(ui, &mut self.cfg.volume, 0.0..=crate::config::VOLUME_MAX, |v| if muted { t!("uit", "off").into() } else { format!("{:.0}%", v * 100.0) });
                let silent = self.cfg.muted || self.cfg.volume <= 0.0;
                let tip = if silent { t!("Geluid aan (Ctrl+M)", "Unmute (Ctrl+M)") } else { t!("Geluid uit (Ctrl+M)", "Mute (Ctrl+M)") };
                if theme::icon_button_sized(ui, if silent { icon::MUTE } else { icon::VOLUME }, tip, 28.0, false).clicked() {
                    if silent && self.cfg.volume <= 0.0 {
                        self.cfg.volume = 0.5;
                    }
                    self.cfg.muted = !silent;
                } else if old != self.cfg.volume {
                    self.cfg.muted = false;
                }
            });
            let info = self.game.audio.as_ref().map(|a| a.device_name.clone()).unwrap_or_default();
            row(ui, t!("Testgeluid", "Test sound"), &info, |ui| {
                test = theme::button(ui, icon::PLAY, t!("Afspelen", "Play")).clicked();
            });
        });
        theme::fold(ui, "sound_more", t!("Meer", "More"), "", false, |ui| {
            group(ui, "", |ui| {
                let help = t!("Kleiner reageert sneller, maar kan gaan kraken", "Smaller reacts faster, but may crackle");
                row(ui, "Buffer", help, |ui| {
                    choose(ui, "audio_buffer", &buffer_label(buffer), 180.0, |ui| {
                        for choice in BUFFER_CHOICES {
                            ui.selectable_value(&mut buffer, choice, buffer_label(choice));
                        }
                    });
                });
                if let Some(a) = &self.game.audio {
                    let in_use = match a.buffer_frames {
                        Some(n) => tf!("{n} frames ({:.1} ms) · {} Hz", "{n} frames ({:.1} ms) · {} Hz", n as f64 * 1000.0 / a.sample_rate as f64, a.sample_rate),
                        None => tf!("Standaard van het apparaat · {} Hz", "Device default · {} Hz", a.sample_rate),
                    };
                    row(ui, t!("Nu in gebruik", "In use now"), a.buffer_note.as_deref().unwrap_or(""), |ui| {
                        ui.label(theme::dim(in_use));
                    });
                }
            });
            self.timing_settings(ui);
        });
        if refresh {
            self.audio_devices = output_device_names();
        }
        if dev != self.cfg.audio_device || buffer != self.cfg.audio_buffer {
            self.cfg.audio_device = dev;
            self.cfg.audio_buffer = buffer;
            self.restart_audio();
        }
        if test {
            if let Some(a) = &self.game.audio {
                let tone = std::sync::Arc::new(test_tone(a.sample_rate));
                let frames = tone.len() / 2;
                a.play_buffer(tone, PlayOpts { choke: Some(GROUP_LISTEN), ..PlayOpts::one_shot(SLOT_NONE, 0, frames, GROUP_LISTEN) });
            } else {
                self.toast_bad(t!("Geen geluidsuitgang gevonden", "No sound output found"));
            }
        }
    }

    /// Hoe snel PadPlay zelf reageert. De USB-verbinding, de Launchpad en de geluidskaart komen daar nog bij.
    fn timing_settings(&mut self, ui: &mut egui::Ui) {
        let mut clear = false;
        group(ui, t!("Vertraging binnen PadPlay", "Delay inside PadPlay"), |ui| {
            let t = &self.timing;
            let none = || t!("nog geen drukken", "no presses yet").to_string();
            row(ui, t!("Van druk tot klank", "From press to sound"), t!("Gemiddeld / langst, op de echte Launchpad", "Average / longest, on the real Launchpad"), |ui| {
                ui.label(theme::dim(t.handled.summary().unwrap_or_else(none)));
            });
            row(ui, t!("Van druk tot licht", "From press to light"), t!("Gemiddeld / langst", "Average / longest"), |ui| {
                ui.label(theme::dim(t.light.summary().unwrap_or_else(none)));
            });
            row(ui, t!("Geluidskaart", "Sound card"), t!("Wat die zelf opgeeft", "As reported by the card itself"), |ui| {
                let ms = self.game.audio.as_ref().map(|a| format!("{:.1} ms", a.output_latency() * 1000.0));
                ui.label(theme::dim(ms.unwrap_or_else(|| t!("geen geluid", "no sound").into())));
            });
            row(ui, t!("Opnieuw meten", "Measure again"), "", |ui| {
                clear = theme::button(ui, icon::RESTART, t!("Wissen", "Clear")).clicked();
            });
        });
        if clear {
            self.timing.reset();
        }
    }

    fn restart_audio(&mut self) {
        self.audio_job = None;
        let old_rate = self.game.audio_rate();
        self.game.set_audio(None);
        let r = AudioEngine::start_with(self.cfg.audio_device.as_deref(), self.cfg.audio_buffer).map_err(|e| e.to_string());
        self.install_audio(r, old_rate, t!("Geluidsuitgang gewisseld", "Sound output changed"));
    }

    /// Koptelefoon ingestoken, geluidskaart eruit, of Windows koos een andere uitgang: het geluid gaat
    /// vanzelf verder op wat er wel is. Het zoeken gebeurt op de achtergrond.
    pub(super) fn audio_tick(&mut self, now: f64) {
        if let Some(a) = &self.game.audio {
            a.tidy();
        }
        if let Some(rx) = &self.audio_job {
            match rx.try_recv() {
                Ok(Some(r)) => {
                    self.audio_job = None;
                    if let Ok(a) = &r {
                        let text = tf!("Geluid gaat verder via {}", "Sound continues on {}", a.device_name);
                        let old_rate = self.game.audio_rate();
                        self.game.set_audio(None);
                        self.install_audio(r, old_rate, &text);
                        self.audio_devices = output_device_names();
                    } else if self.game.audio.as_ref().is_some_and(|a| a.lost()) {
                        self.game.set_audio(None);
                        self.audio_error = r.err().map(|e| tf!("Geen geluid: {e}", "No sound: {e}"));
                        self.toast_bad(t!("De geluidsuitgang is weg. PadPlay blijft zoeken", "The sound output is gone. PadPlay keeps looking"));
                    }
                }
                Ok(None) => self.audio_job = None,
                Err(crossbeam_channel::TryRecvError::Disconnected) => self.audio_job = None,
                Err(crossbeam_channel::TryRecvError::Empty) => {}
            }
            return;
        }
        let gone = self.game.audio.as_ref().is_none_or(|a| a.lost());
        // De gekozen uitgang was er niet: zodra hij er weer is, daarnaartoe.
        let wanted = self.cfg.audio_device.clone();
        let elsewhere = wanted.as_ref().is_some_and(|w| self.game.audio.as_ref().is_some_and(|a| a.device_name != *w));
        if !(gone || elsewhere) || now < self.audio_retry {
            return;
        }
        self.audio_retry = now + 4.0;
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (buffer, ctx) = (self.cfg.audio_buffer, self.ctx.clone());
        std::thread::spawn(move || {
            let here = gone || wanted.as_ref().is_some_and(|w| output_device_names().contains(w));
            let _ = tx.send(here.then(|| AudioEngine::start_with(wanted.as_deref(), buffer).map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
        self.audio_job = Some(rx);
    }

    fn install_audio(&mut self, engine: Result<AudioEngine, String>, old_rate: u32, done: &str) {
        match engine {
            Ok(a) => {
                a.set_volume(self.cfg.loudness());
                self.volume_sent = f32::NAN;
                let new_rate = a.sample_rate;
                let note = a.buffer_note.clone();
                self.game.set_audio(Some(a));
                self.player_audio_changed();
                self.deck.sources.clear();
                self.samples_reload();
                self.looper_reload();
                self.perform_reset();
                self.audio_error = None;
                if new_rate != old_rate {
                    self.reload_current();
                }
                match note {
                    Some(n) => self.toast_info(n),
                    None => self.toast_good(done),
                }
            }
            Err(e) => {
                self.audio_error = Some(tf!("Geen geluid: {e}", "No sound: {e}"));
            }
        }
    }

    // ---------- spelen ----------

    fn game_settings(&mut self, ui: &mut egui::Ui) {
        group(ui, t!("Hulp op de Launchpad", "Help on the Launchpad"), |ui| {
            let gs = &mut self.cfg.game;
            let help = t!("De volgende pad licht steeds feller op. Uit = alleen op het scherm", "The next pad gets brighter and brighter. Off = only on screen");
            switch(ui, t!("Aanwijzingen", "Hints"), help, &mut gs.pad_hints);
            ui.add_enabled_ui(gs.pad_hints, |ui| {
                row(ui, t!("Stijl", "Style"), t!("Druk als de pad op zijn felst is", "Press when the pad is at its brightest"), |ui| {
                    let names: Vec<&str> = HintStyle::ALL.iter().map(|h| h.name()).collect();
                    let cur = HintStyle::ALL.iter().position(|h| *h == gs.hint_style).unwrap_or(0);
                    if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                        gs.hint_style = HintStyle::ALL[i];
                    }
                });
                switch(ui, t!("Pad daarna zwak tonen", "Show the pad after that dimly"), "", &mut gs.show_next_next);
            });
            let help = t!("Alle pads met een stukje branden zwak. Uit = een lege Launchpad", "All pads with a slice glow dimly. Off = an empty Launchpad");
            switch(ui, t!("Indeling laten zien", "Show the layout"), help, &mut gs.device_layout);
            let help = t!("Volumebalk en kloppend logo. Je eigen randlicht brandt altijd", "Volume meter and pulsing logo. Your own edge lights always work");
            switch(ui, t!("Versiering op de rand", "Decoration on the edge"), help, &mut gs.edge_lights);
            switch(ui, t!("Fout = kort rood", "Mistake = red flash"), "", &mut gs.show_wrong);
            switch(ui, t!("Vanzelf naar de juiste pagina", "Go to the right page by itself"), "", &mut gs.auto_page);
            let help = t!("Houd een pad vast en het liedje speelt door tot je loslaat", "Hold a pad and the song keeps playing until you let go");
            switch(ui, t!("Vasthouden = doorspelen", "Hold to keep playing"), help, &mut gs.hold_to_play);
            let help = t!("Nog een keer dezelfde pad speelt dat stukje opnieuw, zonder fout", "Pressing the same pad again replays its slice, without a mistake");
            switch(ui, t!("Snel herhalen", "Quick repeat"), help, &mut gs.retrigger);
        });
        group(ui, t!("Kleuren van de aanwijzing", "Hint colours"), |ui| {
            let colors = &mut self.cfg.game.guide_colors;
            for (label, value, default) in guide_parts(colors) {
                row(ui, label, "", |ui| guide_color(ui, value, default));
            }
            if colors.hit.is_some() {
                row(ui, t!("Begin van de tweede kleur", "Start of the second colour"), t!("Zoveel eerder dan de druk", "This long before the press"), |ui| {
                    ui.add(egui::Slider::new(&mut colors.hit_ms, 30..=500).suffix(" ms"));
                });
            }
        });
        group(ui, "Timing", |ui| {
            let gs = &mut self.cfg.game;
            row(ui, t!("Correctie", "Correction"), t!("Steeds te laat? Hoger. Te vroeg? Lager", "Always late? Higher. Early? Lower"), |ui| {
                ui.add(egui::Slider::new(&mut gs.offset_ms, -200.0..=200.0).suffix(" ms"));
            });
            row(ui, t!("Ruimte voor fouten", "Room for mistakes"), "", |ui| {
                ui.add(egui::Slider::new(&mut gs.leniency, 0.6..=2.0).custom_formatter(|v, _| format!("{v:.1}×")));
            });
            row(ui, t!("Aftellen in Ritme", "Count-in for Rhythm"), "", |ui| {
                ui.add(egui::Slider::new(&mut gs.lead_in, 0.0..=5.0).suffix(" s"));
            });
            if let Some(ms) = self.game.stats.mean_offset_ms() {
                row(ui, t!("Overnemen uit je laatste spel", "Take over from your last game"), &format!("{ms:+.0} ms"), |ui| {
                    if theme::button(ui, icon::CHECK, t!("Gebruiken", "Use")).clicked() {
                        self.cfg.game.offset_ms = (self.cfg.game.offset_ms + ms).clamp(-200.0, 200.0);
                    }
                });
            }
        });
        group(ui, t!("Verder", "Other"), |ui| {
            switch(ui, t!("Daarna het volgende liedje", "Then the next song"), "", &mut self.cfg.auto_next);
            switch(ui, t!("Titel en score over de Launchpad", "Title and score across the Launchpad"), t!("Als lopende tekst", "As scrolling text"), &mut self.cfg.scroll_title);
            switch(ui, t!("Lettertoetsen tikken de pad", "Letter keys tap the pad"), t!("Spelen zonder Launchpad", "Play without a Launchpad"), &mut self.cfg.keyboard_pads);
        });
    }

    /// Hoe de stukjes van een nieuw liedje over de pads verdeeld worden.
    fn layout_settings(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(theme::dim(t!("Zo komen de stukjes van een nieuw liedje op de pads.", "This is how the slices of a new song land on the pads."))).wrap());
        ui.add_space(10.0);
        let mut pick = None;
        let w = (ui.available_width() - 12.0) / 2.0;
        for pair in LayoutStyle::ALL.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for style in pair {
                    if layout_card(ui, *style, self.cfg.layout_style == *style, vec2(w, 116.0)) {
                        pick = Some(*style);
                    }
                }
            });
            ui.add_space(6.0);
        }
        if let Some(style) = pick {
            // Opnieuw indelen met de nieuwe stijl (eigen versies blijven staan).
            self.cfg.layout_style = style;
            self.set_difficulty(self.cfg.difficulty);
            self.toast_good(tf!("Indeling: {}", "Layout: {}", style.name()));
        }
    }

    /// Wat de knoppen boven en rechts van de Launchpad doen.
    fn button_settings(&mut self, ui: &mut egui::Ui) {
        let id = ui.scope_id().with("buttons_jam");
        let mut jam = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        group(ui, "", |ui| {
            let current = (0..ButtonMap::PRESETS).find(|i| ButtonMap::preset(*i) == self.cfg.buttons);
            let mut names = ButtonMap::preset_names().to_vec();
            if current.is_none() {
                names.push(t!("Eigen", "Custom"));
            }
            row(ui, t!("Voorinstelling", "Preset"), "", |ui| {
                if let Some(i) = theme::segmented(ui, &names, current.unwrap_or(names.len() - 1), &[]).filter(|i| *i < ButtonMap::PRESETS) {
                    self.cfg.buttons = ButtonMap::preset(i);
                }
            });
            row(ui, t!("Geldt bij", "Applies to"), t!("Vrij spelen heeft een eigen indeling, om te loopen", "Free play has its own layout, for looping"), |ui| {
                if let Some(i) = theme::segmented(ui, &[t!("Speelmodi", "Play modes"), t!("Vrij spelen", "Free play")], jam as usize, &[]) {
                    jam = i == 1;
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(id, jam));
        let choices = ButtonAction::choices();
        let edit = |ui: &mut egui::Ui, slots: &mut [ButtonAction; 8], salt: &str| {
            for (i, a) in slots.iter_mut().enumerate() {
                row(ui, &format!("{}", i + 1), "", |ui| {
                    choose(ui, &format!("{salt}{i}"), &a.name(), 200.0, |ui| {
                        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                            for c in &choices {
                                ui.selectable_value(a, *c, c.name());
                            }
                        });
                    });
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 10.0, theme::DEVICE());
                    ui.painter().circle_filled(r.center(), 6.0, if *a == ButtonAction::None { theme::DEVICE_SIDE } else { theme::led(a.color()) });
                });
            }
        };
        let b = &mut self.cfg.buttons;
        let half = (ui.available_width() - 20.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.push_id("top", |ui| {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    group(ui, t!("Bovenrij", "Top row"), |ui| edit(ui, if jam { &mut b.jam_top } else { &mut b.play_top }, if jam { "jt" } else { "pt" }));
                });
            });
            ui.push_id("right", |ui| {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    group(ui, t!("Rechterkolom", "Right column"), |ui| edit(ui, if jam { &mut b.jam_right } else { &mut b.play_right }, if jam { "jr" } else { "pr" }));
                });
            });
        });
    }

    // ---------- licht en weergave ----------

    fn light_settings(&mut self, ui: &mut egui::Ui) {
        let mut idle = self.cfg.idle;
        group(ui, t!("Als je niet speelt", "When you are not playing"), |ui| {
            let help = t!("Bewegen mee met het liedje onderaan, in de kleur van het hoesje", "Move along with the song below, in the colour of its cover art");
            switch(ui, t!("Muziekbalken", "Music bars"), help, &mut self.cfg.music_lights);
            row(ui, t!("Rustige animatie", "Calm animation"), t!("Als er niets speelt", "When nothing is playing"), |ui| {
                choose(ui, "idle", idle.name(), 180.0, |ui| {
                    for s in IdleStyle::ALL {
                        ui.selectable_value(&mut idle, s, s.name());
                    }
                });
            });
        });
        self.cfg.idle = idle;
        if self.cfg.play_tab {
            group(ui, t!("Lichtshow bij Spelen", "Light show in Play"), |ui| {
                let s = &mut self.cfg.show;
                row(ui, t!("Hoeveelheid", "Amount"), t!("Hoe druk de show is", "How busy the show is"), |ui| {
                    slider(ui, &mut s.intensity, 0.0..=1.0, |v| format!("{:.0}%", v * 100.0));
                });
                switch(ui, t!("Effect bij elke druk", "Effect on every press"), "", &mut s.press_effects);
                switch(ui, t!("Achtergrondgloed", "Background glow"), t!("Zacht, in de kleur van het deel", "Soft, in the colour of the part"), &mut s.background);
                switch(ui, t!("Volumebalk rechts", "Volume meter on the right"), "", &mut s.vu_meter);
                switch(ui, t!("Logo op de maat", "Logo on the beat"), "", &mut s.logo_pulse);
            });
        }
    }

    fn look_settings(&mut self, ui: &mut egui::Ui) {
        // Altijd in twee talen, zodat je hem terugvindt als de app in de verkeerde taal staat.
        group(ui, "", |ui| {
            row(ui, "Taal · Language", t!("Wisselt meteen", "Changes right away"), |ui| {
                let names: Vec<&str> = Language::ALL.iter().map(|l| l.name()).collect();
                let cur = Language::ALL.iter().position(|l| *l == self.cfg.language).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.language = Language::ALL[i];
                }
            });
        });
        heading(ui, t!("Thema", "Theme"));
        ui.spacing_mut().item_spacing.y = 12.0;
        let w = (ui.available_width() - 24.0) / 3.0;
        for three in ThemeMode::ALL[1..].chunks(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for mode in three {
                    if theme_card(ui, *mode, self.cfg.theme == *mode, vec2(w, (w * 0.62).round()), &mut self.cfg.theme_colors) {
                        self.cfg.theme = *mode;
                    }
                }
            });
        }
        if system_card(ui, self.cfg.theme == ThemeMode::System) {
            self.cfg.theme = ThemeMode::System;
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(18.0);
        let mut shortcut = false;
        group(ui, "Logo", |ui| {
            let fits = crate::shortcut::is_current(theme::logo_colors());
            let about = if fits {
                t!("De snelkoppeling heeft de kleur van je thema", "The shortcut has your theme's colour")
            } else {
                t!("Zet PadPlay in de kleur van je thema op je bureaublad", "Puts PadPlay on your desktop in your theme's colour")
            };
            row(ui, t!("Snelkoppeling", "Shortcut"), about, |ui| {
                let tip = t!("Snelkoppelingen naar PadPlay die je al hebt krijgen ook deze kleur", "Shortcuts to PadPlay that you already have get this colour too");
                shortcut = theme::button(ui, icon::SAVE, t!("Snelkoppeling bijwerken", "Update shortcut")).on_hover_text(tip).clicked();
            });
        });
        if shortcut {
            match crate::shortcut::update(theme::logo_colors()) {
                Ok(()) => self.toast_good(t!("Je snelkoppeling heeft nu de kleur van je thema", "Your shortcut now has your theme's colour")),
                Err(e) => self.toast_bad(tf!("De snelkoppeling kan niet gemaakt worden: {e:#}", "The shortcut can't be made: {e:#}")),
            }
        }
        group(ui, t!("Scherm", "Screen"), |ui| {
            row(ui, t!("Grootte", "Size"), t!("Van alle letters en knoppen", "Of all text and buttons"), |ui| {
                let opts = [("85%", 0.85f32), ("100%", 1.0), ("115%", 1.15), ("130%", 1.3)];
                let cur = opts.iter().position(|o| (o.1 - self.cfg.ui_scale).abs() < 0.01).unwrap_or(1);
                if let Some(i) = theme::segmented(ui, &opts.map(|o| o.0), cur, &[]) {
                    self.cfg.ui_scale = opts[i].1;
                }
            });
            switch(ui, t!("Hoesjes tonen", "Show cover art"), "", &mut self.cfg.show_covers);
            switch(ui, t!("Muziek als raster", "Music as a grid"), t!("Uit = als lijst", "Off = as a list"), &mut self.cfg.library_grid);
        });
        group(ui, t!("Extra schermen", "Extra screens"), |ui| {
            switch(ui, t!("Spelen", "Play"), t!("Meespelen met aanwijzingen en scores", "Play along with hints and scores"), &mut self.cfg.play_tab);
            switch(ui, "Looper", t!("Zelf beats, melodieën en mixen maken", "Make your own beats, melodies and mixes"), &mut self.cfg.looper_tab);
        });
    }
}

/// Kaart van een manier van indelen: een klein bord met de verdeling, de naam en de uitleg.
fn layout_card(ui: &mut egui::Ui, style: LayoutStyle, on: bool, size: Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, style.name()));
    let edge = if on { Stroke::new(2.0, theme::ACCENT()) } else { Stroke::new(1.0, theme::BORDER()) };
    ui.painter().rect(rect, CornerRadius::same(theme::CARD_RADIUS), if resp.hovered() { theme::HOVER() } else { theme::RAISED() }, edge, egui::StrokeKind::Inside);
    let board = Rect::from_min_size(rect.min + Vec2::splat(14.0), Vec2::splat(rect.height() - 28.0));
    ui.painter().rect_filled(board, CornerRadius::same(8), theme::DEVICE());
    let cell = (board.width() - 8.0) / 8.0;
    for (x, y) in Pad::all_grid().filter_map(Pad::grid_pos) {
        let (x, y) = (usize::from(x), usize::from(y));
        let k = match style {
            LayoutStyle::Patterns => x / 4 + y / 2 * 2,
            LayoutStyle::Halves => x / 4,
            LayoutStyle::Rows => y,
            LayoutStyle::Scatter => (x * 5 + y * 3 + x * y) % 7,
        };
        let r = Rect::from_min_size(board.min + Vec2::splat(4.0) + vec2(x as f32, y as f32) * cell, Vec2::splat(cell)).shrink(1.0);
        ui.painter().rect_filled(r, CornerRadius::same(2), theme::led(crate::device::color::SECTION_PALETTE[k % 5]).gamma_multiply(0.9));
    }
    let x = board.right() + 16.0;
    let right = rect.right() - if on { 38.0 } else { 14.0 };
    let name = ui.painter().layout_no_wrap(style.name().to_string(), FontId::new(14.0, theme::semibold()), theme::TEXT());
    let about = ui.painter().layout(style.description().to_string(), FontId::proportional(12.0), theme::MUTED(), right - x);
    let y = rect.center().y - (name.size().y + 4.0 + about.size().y) / 2.0;
    let below = y + name.size().y + 4.0;
    ui.painter().galley(pos2(x, y), name, theme::TEXT());
    ui.painter().galley(pos2(x, below), about, theme::MUTED());
    if on {
        ui.painter().text(pos2(rect.right() - 20.0, rect.top() + 20.0), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(13.0), theme::ACCENT());
    }
    resp.clicked() && !on
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_in_the_list_and_grouped() {
        let all = SettingsPage::ALL;
        // Pagina's van één onderwerp staan bij elkaar, anders komt een kopje twee keer.
        let mut seen: Vec<&str> = Vec::new();
        for p in all {
            if seen.last() != Some(&p.heading()) {
                assert!(!seen.contains(&p.heading()), "{p:?}");
                seen.push(p.heading());
            }
        }
        assert!(all.contains(&SettingsPage::default()));
    }

    #[test]
    fn every_shortcut_has_two_languages() {
        for (dutch, english) in {
            let nl = shortcut_list(true);
            crate::i18n::set(Language::English);
            nl.into_iter().zip(shortcut_list(true))
        } {
            assert_eq!(dutch.1.len(), english.1.len());
            assert!(dutch.1.iter().zip(&english.1).all(|(a, b)| a.1 != b.1), "{}", dutch.0);
        }
    }
}
