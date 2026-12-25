//! Wat Samples en de Looper delen: liedjes uit je bibliotheek met hun tempo, toonsoort en
//! golfvormen, en het tekenen daarvan.

use super::App;
use super::theme;
use crate::analysis::Analysis;
use crate::analysis::key::{self, SongKey};
use crate::mix::{Grid, SourceCache};
use crate::song::parts::{self, Part};
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Vec2, pos2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Alles wat je over een liedje moet weten om er stukken uit te gebruiken.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub path: PathBuf,
    pub key: String,
    pub title: String,
    pub duration: f64,
    pub analysis: Analysis,
    pub grid: Option<Grid>,
    pub tone: Option<SongKey>,
    /// Gegevens van de losse sporen, als het gesplitst is.
    pub info: Option<Arc<parts::Info>>,
}

/// Golfvorm van het hele liedje: waarden per seconde.
const SONG_WAVE: f64 = 100.0;

impl Facts {
    /// Piek tussen twee tijden; `part` = één spoor, anders het hele liedje.
    pub fn peak(&self, part: Option<Part>, from: f64, to: f64) -> f32 {
        let (wave, rate): (&[f32], f64) = match (part, &self.info) {
            (Some(p), Some(i)) => (i.wave(p), parts::WAVE_RATE),
            _ => (&self.analysis.waveform, SONG_WAVE),
        };
        peak(wave, rate, from, to)
    }
}

/// Hoogste waarde tussen twee tijden; tussen twee meetpunten in een vloeiende lijn.
pub fn peak(wave: &[f32], rate: f64, from: f64, to: f64) -> f32 {
    if to <= 0.0 {
        return 0.0;
    }
    let (a, b) = (from.max(0.0) * rate, to * rate);
    if b - a < 1.0 {
        let i = a as usize;
        let (x, y) = (wave.get(i).copied().unwrap_or(0.0), wave.get(i + 1).copied().unwrap_or(0.0));
        return x + (y - x) * (a.fract() as f32);
    }
    let (a, b) = (a as usize, b.ceil() as usize);
    wave.get(a.min(wave.len())..b.min(wave.len())).map_or(0.0, |w| w.iter().copied().fold(0.0, f32::max))
}

/// Een gevulde golfvorm. `f` geeft de piek (0..1) tussen twee x-posities.
pub fn paint_wave(p: &egui::Painter, rect: Rect, color: Color32, f: impl Fn(f32, f32) -> f32) {
    let clip = rect.intersect(p.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let step = 1.5f32;
    let n = (clip.width() / step).ceil() as usize + 1;
    let mut m = Mesh::default();
    m.reserve_vertices(n * 2);
    m.reserve_triangles(n * 2);
    let (mid, half) = (rect.center().y, rect.height() / 2.0 - 1.0);
    for i in 0..n {
        let x = (clip.left() + i as f32 * step).min(clip.right());
        // Iets omhoog gebogen, zodat zachte stukken ook te zien zijn.
        let h = f(x, x + step).clamp(0.0, 1.0).powf(0.75) * half + 0.5;
        m.colored_vertex(pos2(x, mid - h), color);
        m.colored_vertex(pos2(x, mid + h), color);
        if i > 0 {
            let k = (i * 2) as u32;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(Shape::mesh(m));
}

/// Regel van de liedjeslijst.
pub enum ShelfAct {
    Open(usize),
    /// Rechts geklikt of de drie puntjes: het menu hoort bij dit liedje.
    Menu(usize, egui::Response),
}

pub struct Deck {
    facts: HashMap<PathBuf, Option<Arc<Facts>>>,
    tx: Sender<(PathBuf, Result<Facts, String>)>,
    rx: Receiver<(PathBuf, Result<Facts, String>)>,
    /// Ingelezen geluid, gedeeld door Samples en de Looper.
    pub sources: SourceCache,
    pub search: String,
    shown: Vec<usize>,
    shown_for: Option<(String, usize, u64)>,
    split: std::collections::HashSet<String>,
    split_gen: Option<u64>,
}

impl Default for Deck {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self { facts: HashMap::new(), tx, rx, sources: SourceCache::default(), search: String::new(), shown: Vec::new(), shown_for: None, split: std::collections::HashSet::new(), split_gen: None }
    }
}

fn gather(path: &Path, title: &str) -> anyhow::Result<Facts> {
    let key = crate::util::file_key(path);
    if key.is_empty() {
        anyhow::bail!(t!("het bestand is er niet meer", "the file is gone"));
    }
    let info = parts::info(&key).filter(|_| parts::exists(&key)).map(Arc::new);
    let (analysis, tone) = match (crate::analysis::load_cached(&key), &info) {
        (Some(a), Some(i)) => (a, i.key),
        _ => {
            let (audio, a) = crate::analysis::analyze_file(path)?;
            let tone = info.as_ref().map_or_else(|| key::detect(&audio.samples, audio.sample_rate), |i| i.key);
            (a, tone)
        }
    };
    let duration = info.as_ref().map_or(analysis.duration, |i| i.duration.max(analysis.duration));
    Ok(Facts { path: path.to_path_buf(), key, title: title.to_string(), duration, grid: Grid::of(&analysis), analysis, tone, info })
}

impl Deck {
    /// Gegevens van een liedje; worden de eerste keer op de achtergrond opgehaald.
    pub fn facts(&mut self, ctx: &egui::Context, path: &Path, title: &str) -> Option<Arc<Facts>> {
        if let Some(f) = self.facts.get(path) {
            return f.clone();
        }
        self.facts.insert(path.to_path_buf(), None);
        let (tx, ctx, p, t) = (self.tx.clone(), ctx.clone(), path.to_path_buf(), title.to_string());
        std::thread::spawn(move || {
            let r = gather(&p, &t).map_err(|e| format!("{e:#}"));
            let _ = tx.send((p, r));
            ctx.request_repaint();
        });
        None
    }

    /// Alleen als het al opgehaald is.
    pub fn known(&self, path: &Path) -> Option<Arc<Facts>> {
        self.facts.get(path).cloned().flatten()
    }

    /// Nieuwe gegevens nodig (net gesplitst, verplaatst, of weggehaald).
    pub fn forget(&mut self, path: &Path) {
        self.facts.remove(path);
    }

    pub fn is_split(&self, key: &str) -> bool {
        self.split.contains(key)
    }
}

impl App {
    /// Elke frame, welk scherm ook open is.
    pub(super) fn deck_tick(&mut self) {
        let news: Vec<_> = self.deck.rx.try_iter().collect();
        for (path, r) in news {
            match r {
                Ok(f) => {
                    self.deck.facts.insert(path, Some(Arc::new(f)));
                }
                Err(e) => {
                    self.deck.facts.remove(&path);
                    self.samples_song_failed(&path);
                    self.toast_bad(tf!("Dit liedje kan niet geopend worden: {e}", "This song can't be opened: {e}"));
                }
            }
        }
        if self.deck.split_gen != Some(self.extras.generation) {
            self.deck.split_gen = Some(self.extras.generation);
            self.deck.split = parts::all().into_iter().collect();
            let split = &self.deck.split;
            // Wie nog als niet-gesplitst bekend stond, opnieuw ophalen.
            self.deck.facts.retain(|_, f| f.as_ref().is_none_or(|f| f.info.is_some() == split.contains(&f.key)));
        }
    }

    /// Het zoekveld boven de liedjes.
    pub(super) fn shelf_search(&mut self, ui: &mut egui::Ui) -> egui::Response {
        theme::search_field(ui, &mut self.deck.search, t!("Zoek een liedje", "Search songs"))
    }

    /// Zoekbare lijst met liedjes voor in een browserkolom.
    pub(super) fn song_shelf(&mut self, ui: &mut egui::Ui, current: Option<&Path>, drag: bool) -> Option<ShelfAct> {
        self.shelf_search(ui);
        ui.add_space(6.0);
        self.song_list(ui, current, drag)
    }

    /// Alleen de lijst, zonder zoekveld.
    pub(super) fn song_list(&mut self, ui: &mut egui::Ui, current: Option<&Path>, drag: bool) -> Option<ShelfAct> {
        const ROW: f32 = 46.0;
        let stamp = (self.deck.search.clone(), self.library.tracks.len(), self.extras.generation);
        if self.deck.shown_for.as_ref() != Some(&stamp) {
            let q = self.deck.search.to_lowercase();
            let words: Vec<&str> = q.split_whitespace().collect();
            let mut v: Vec<(bool, String, usize)> = self
                .library
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    let name = t.display().to_lowercase();
                    // Gesplitste liedjes bovenaan: daar kun je meteen mee aan de slag.
                    words.iter().all(|w| name.contains(w)).then(|| (!self.deck.split.contains(&t.key()), name, i))
                })
                .collect();
            v.sort();
            self.deck.shown = v.into_iter().map(|x| x.2).collect();
            self.deck.shown_for = Some(stamp);
        }
        if self.deck.shown.is_empty() {
            ui.add_space(8.0);
            let text = if self.library.tracks.is_empty() { t!("Kies eerst een muziekmap bij Muziek.", "Choose a music folder in Music first.") } else { t!("Niets gevonden.", "Nothing found.") };
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(theme::small_label(text)).wrap());
            });
            return None;
        }
        let mut act = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW - ui.spacing().item_spacing.y, self.deck.shown.len(), |ui, rows| {
            for k in rows {
                let i = self.deck.shown[k];
                let Some(t) = self.library.tracks.get(i) else { continue };
                let art = if self.cfg.show_covers { self.covers.get(&self.ctx, &t.path) } else { None };
                let on = current == Some(t.path.as_path());
                let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW - ui.spacing().item_spacing.y), if drag { Sense::click_and_drag() } else { Sense::click() });
                let p = ui.painter();
                if on || r.hovered() {
                    p.rect_filled(rect, CornerRadius::same(theme::PILL), if on { theme::PRESSED() } else { theme::HOVER() });
                }
                let split = self.deck.split.contains(&t.key());
                let pic = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(34.0));
                match &art {
                    Some(tex) => theme::paint_cover(p, pic, Some(tex), theme::FAINT()),
                    None => super::library::placeholder(p, pic, &t.title),
                }
                let left = pic.right() + 10.0;
                let w = rect.right() - left - if split { 28.0 } else { 8.0 };
                let font = if on { FontId::new(12.5, theme::semibold()) } else { FontId::proportional(12.5) };
                let sub = match (t.artist.is_empty(), t.bpm) {
                    (false, Some(b)) => format!("{} · {b:.0} BPM", t.artist),
                    (false, None) => t.artist.clone(),
                    (true, Some(b)) => format!("{b:.0} BPM"),
                    (true, None) => crate::util::fmt_time(t.duration),
                };
                let small = FontId::proportional(11.0);
                p.text(pos2(left, rect.center().y - 7.5), Align2::LEFT_CENTER, super::library::fit(ui, &t.title, &font, w), font, theme::TEXT());
                p.text(pos2(left, rect.center().y + 8.0), Align2::LEFT_CENTER, super::library::fit(ui, &sub, &small, w), small, theme::MUTED());
                if split {
                    part_dots(p, pos2(rect.right() - 14.0, rect.center().y));
                }
                if drag && r.drag_started() {
                    r.dnd_set_drag_payload(super::shell::Dragged::Tracks(vec![t.path.clone()]));
                }
                let r = if split { r.on_hover_text(t!("Gesplitst: drums, bas, zang en melodie los te gebruiken", "Split: drums, bass, vocals and melody can be used separately")) } else { r };
                if r.clicked() {
                    act = Some(ShelfAct::Open(i));
                } else if r.secondary_clicked() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r)) {
                    act = Some(ShelfAct::Menu(i, r));
                }
            }
        });
        act
    }
}

/// Vier kleine stippen: dit liedje is gesplitst.
fn part_dots(p: &egui::Painter, c: Pos2) {
    for (k, part) in Part::ALL.into_iter().enumerate() {
        let at = c + Vec2::new(if k % 2 == 0 { -3.0 } else { 3.0 }, if k < 2 { -3.0 } else { 3.0 });
        p.circle_filled(at, 2.0, theme::led(crate::samples::part_color(part)));
    }
}

/// Klein vierkant knopje met een letter (M en S naast een spoor).
pub fn letter_button(ui: &mut egui::Ui, rect: Rect, letter: &str, on: bool, color: Color32, tooltip: &str) -> bool {
    let r = ui.interact(rect, ui.scope_id().with(("letter", letter, rect.min.x as i32, rect.min.y as i32)), Sense::click());
    let fill = if on {
        color
    } else if r.hovered() {
        theme::HOVER()
    } else {
        theme::RAISED()
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), fill);
    if !on {
        p.rect_stroke(rect, CornerRadius::same(4), egui::Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, letter, FontId::new(10.5, theme::semibold()), if on { ink_on(color) } else { theme::MUTED() });
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tooltip));
    r.on_hover_text(tooltip).clicked()
}

/// Zwart of wit, wat het best te lezen is op deze kleur.
pub fn ink_on(c: Color32) -> Color32 {
    let light = u32::from(c.r()) * 3 + u32::from(c.g()) * 6 + u32::from(c.b());
    if light > 1400 { Color32::from_black_alpha(215) } else { Color32::WHITE }
}

/// Deel van een liedje ("Refrein", "Deel C") in de taal van de app; bewaard blijft de Nederlandse naam.
pub fn section_label(name: &str) -> String {
    match name {
        "Refrein" => t!("Refrein", "Chorus").into(),
        "Couplet" => t!("Couplet", "Verse").into(),
        "Thema" => t!("Thema", "Theme").into(),
        "Brug" => t!("Brug", "Bridge").into(),
        _ => name.strip_prefix("Deel ").map_or_else(|| name.to_string(), |x| tf!("Deel {x}", "Part {x}")),
    }
}

/// De toonsoort in de taal van de app.
pub fn tone_label(k: SongKey) -> String {
    k.name().replace("mineur", t!("mineur", "minor")).replace("majeur", t!("majeur", "major"))
}

/// Ronde speelknop in de accentkleur.
pub fn play_button(ui: &mut egui::Ui, playing: bool, tooltip: &str) -> bool {
    play_button_sized(ui, playing, tooltip, 32.0)
}

pub fn play_button_sized(ui: &mut egui::Ui, playing: bool, tooltip: &str, size: f32) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    ui.painter().circle_filled(rect.center(), size / 2.0, if r.hovered() { theme::ACCENT().gamma_multiply(0.85) } else { theme::ACCENT() });
    if playing {
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), Vec2::splat(size * 0.3)), CornerRadius::same(2), theme::ON_ACCENT());
    } else {
        theme::paint_play(ui.painter(), rect.center() + Vec2::new(size * 0.02, 0.0), size * 0.19, false, theme::ON_ACCENT());
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    r.on_hover_text(tooltip).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_are_found_between_and_across_points() {
        let w = [0.0, 1.0, 0.5, 0.2];
        assert_eq!(peak(&w, 1.0, 0.0, 4.0), 1.0);
        assert_eq!(peak(&w, 1.0, 2.0, 4.0), 0.5);
        assert!((peak(&w, 1.0, 0.5, 0.6) - 0.5).abs() < 1e-6, "tussen twee punten in");
        assert_eq!(peak(&w, 1.0, 9.0, 12.0), 0.0);
        assert_eq!(peak(&w, 1.0, -3.0, -1.0), 0.0);
    }
}
