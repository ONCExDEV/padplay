//! Looper: twee liedjes mixen. Kies wat je van elk liedje wilt horen; tempo, toonsoort en de plek
//! van de refreinen gaan vanzelf.

use super::App;
use super::deck::{Facts, ShelfAct};
use super::theme::{self, icon};
use crate::mix::{BAR, Clip, Content, Tempo};
use crate::song::parts::Part;
use eframe::egui::{self, Align2, CornerRadius, FontId, Sense, Stroke, Vec2, pos2};
use std::path::PathBuf;

type Choice = (&'static str, &'static [Part]);

/// Wat je van het eerste en van het tweede liedje kunt nemen.
fn choices(k: usize) -> [Choice; 3] {
    if k == 0 {
        [(t!("Zonder zang", "No vocals"), &[Part::Drums, Part::Bass, Part::Rest]), (t!("Drums + bas", "Drums + bass"), &[Part::Drums, Part::Bass]), ("Drums", &[Part::Drums])]
    } else {
        [(t!("Zang", "Vocals"), &[Part::Vocals]), (t!("Zang + rest", "Vocals + rest"), &[Part::Vocals, Part::Rest]), (t!("Alles", "Everything"), &[])]
    }
}

pub struct Blend {
    songs: [Option<(PathBuf, String)>; 2],
    pick: [usize; 2],
    /// Voor welk liedje je nu kiest.
    slot: usize,
    align: bool,
}

/// Een mix die klaarstaat tot beide liedjes gelezen en gesplitst zijn.
pub struct Pending {
    pub songs: [super::looper::Incoming; 2],
    align: bool,
}

/// Op welke tel van het liedje het hardste deel begint, gerekend zoals de clip telt.
fn chorus(f: &Facts, factor: f64) -> Option<f64> {
    let a = &f.analysis;
    let top = a.sections.iter().map(|s| s.energy).fold(0.0, f32::max);
    let s = a.sections.iter().find(|s| s.energy >= top - 0.02)?;
    let t = *a.bars.get(s.start_bar)?;
    Some((f.grid.as_ref()?.clone().scaled(factor).beat(t) / BAR).round() * BAR)
}

impl App {
    pub(super) fn open_blend(&mut self) {
        self.looper.blend = Some(Blend { songs: [None, None], pick: [0, 0], slot: 0, align: true });
        self.deck.search.clear();
    }

    pub(super) fn blend_window(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.looper.blend.take() else { return };
        let (mut close, mut go) = (false, false);
        let height = (ctx.content_rect().height() - 360.0).clamp(140.0, 340.0);
        let resp = theme::modal(ctx, "padplay_blend").show(ctx, |ui| {
            ui.set_width(580.0);
            ui.horizontal(|ui| {
                ui.label(theme::title(t!("Twee liedjes mixen", "Mix two songs")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = theme::icon_button(ui, icon::CLOSE, t!("Sluiten (Esc)", "Close (Esc)")).clicked();
                });
            });
            ui.add_space(8.0);
            ui.columns(2, |cols| {
                for (k, ui) in cols.iter_mut().enumerate() {
                    if self.blend_card(ui, &b, k) {
                        b.slot = k;
                    }
                    ui.add_space(4.0);
                    if let Some(i) = theme::segmented(ui, &choices(k).map(|c| c.0), b.pick[k], &[]) {
                        b.pick[k] = i;
                    }
                }
            });
            ui.add_space(10.0);
            let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let mut list = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("blend_songs"));
            let current = b.songs[b.slot].as_ref().map(|s| s.0.clone());
            if let Some(ShelfAct::Open(i)) = self.song_shelf(&mut list, current.as_deref(), false) {
                let t = &self.library.tracks[i];
                let (path, title) = (t.path.clone(), t.title.clone());
                // Alvast lezen, dan staat het tempo er zo.
                let c = self.ctx.clone();
                self.deck.facts(&c, &path, &title);
                b.songs[b.slot] = Some((path, title));
                if b.songs[1 - b.slot].is_none() {
                    b.slot = 1 - b.slot;
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                theme::toggle(ui, &mut b.align);
                ui.label(t!("Refreinen op elkaar", "Line up the choruses"))
                    .on_hover_text(t!("Schuift de liedjes zo dat de hardste stukken samenvallen", "Moves the songs so their loudest parts fall together"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = b.songs.iter().all(Option::is_some);
                    go = ui.add_enabled_ui(ready, |ui| theme::primary_button(ui, icon::CHECK, t!("Mixen", "Mix"))).inner.clicked();
                    let todo = b
                        .songs
                        .iter()
                        .zip(b.pick)
                        .enumerate()
                        .filter(|(k, (s, p))| !choices(*k)[*p].1.is_empty() && s.as_ref().is_some_and(|s| !self.deck.is_split(&crate::util::file_key(&s.0))))
                        .count();
                    // Ver uit elkaar liggende tempo's: zeggen wat er gebeurt.
                    if let Some(by) = self.blend_stretch(&b).filter(|x| *x > 1.18) {
                        ui.label(egui::RichText::new(tf!("Tempo's verschillen {:.0}%", "Tempos differ by {:.0}%", (by - 1.0) * 100.0)).size(11.5).color(theme::WARN)).on_hover_text(t!(
                            "Het tweede liedje wordt flink sneller of trager gemaakt. Liedjes met bijna hetzelfde tempo klinken samen het mooist",
                            "The second song is sped up or slowed down a lot. Songs with nearly the same tempo sound best together"
                        ));
                    } else if todo > 0 {
                        ui.label(theme::small_label(if todo == 1 { t!("Splitst eerst één liedje", "Splits one song first") } else { t!("Splitst eerst beide liedjes", "Splits both songs first") }))
                            .on_hover_text(t!("Dat hoeft maar één keer per liedje", "Only needed once per song"));
                    }
                });
            });
        });
        if go {
            let [Some(one), Some(two)] = b.songs else { return };
            let mk = |k: usize, s: (PathBuf, String)| super::looper::Incoming::new(s.0, s.1, choices(k)[b.pick[k]].1, None);
            let pending = Pending { songs: [mk(0, one), mk(1, two)], align: b.align };
            self.looper_new();
            self.looper.view = super::looper::View::Timeline;
            self.looper.mixing = Some(pending);
        } else if !close && !resp.should_close() {
            self.looper.blend = Some(b);
        }
    }

    /// Hoeveel het tweede liedje sneller of trager moet (1 = niet).
    fn blend_stretch(&self, b: &Blend) -> Option<f64> {
        let bpm = |k: usize| Some(self.deck.known(&b.songs[k].as_ref()?.0)?.grid.as_ref()?.bpm);
        let (one, two) = (bpm(0)?, bpm(1)?);
        let r = one / (two * crate::mix::tempo_factor(two, one));
        Some(r.max(1.0 / r))
    }

    /// Eén van de twee liedjes; `true` als je erop klikt.
    fn blend_card(&self, ui: &mut egui::Ui, b: &Blend, k: usize) -> bool {
        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
        let p = ui.painter();
        let on = b.slot == k;
        p.rect_filled(rect, CornerRadius::same(10), if r.hovered() { theme::HOVER() } else { theme::RAISED() });
        p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(if on { 1.5 } else { 1.0 }, if on { theme::ACCENT() } else { theme::BORDER() }), egui::StrokeKind::Inside);
        let font = FontId::new(13.5, theme::semibold());
        let small = FontId::proportional(11.5);
        let x = rect.left() + 12.0;
        match &b.songs[k] {
            Some((path, title)) => {
                let sub = match self.deck.known(path) {
                    Some(f) => [f.grid.as_ref().map(|g| format!("{:.0} BPM", g.bpm)), f.tone.map(super::deck::tone_label)].into_iter().flatten().collect::<Vec<_>>().join(" · "),
                    None => t!("Wordt gelezen…", "Reading…").into(),
                };
                p.text(pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, super::library::fit(ui, title, &font, rect.width() - 24.0), font, theme::TEXT());
                p.text(pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, sub, small, theme::MUTED());
            }
            None => {
                p.text(
                    pos2(x, rect.center().y),
                    Align2::LEFT_CENTER,
                    if k == 0 { t!("Eerste liedje: de muziek", "First song: the music") } else { t!("Tweede liedje: de zang", "Second song: the vocals") },
                    FontId::proportional(13.0),
                    theme::MUTED(),
                );
            }
        }
        r.clicked()
    }

    /// Zijn beide liedjes zover, dan komen ze samen op de tijdlijn.
    pub(super) fn blend_tick(&mut self) {
        let Some(mut m) = self.looper.mixing.take() else { return };
        let [a, b] = &mut m.songs;
        let (one, two) = match (self.looper_ready(a), self.looper_ready(b)) {
            // Gestopt met splitsen of niet te lezen: dan wordt het niets.
            (Err(()), _) | (_, Err(())) => return,
            (Ok(Some(x)), Ok(Some(y))) => (x, y),
            _ => {
                self.looper.mixing = Some(m);
                return;
            }
        };
        self.looper_place(&one, a);
        self.looper_place(&two, b);
        let s = &mut self.looper.session;
        s.name = format!("{} × {}", one.title, two.title);
        // Alleen de twee liedjes, zonder de lege sporen van een nieuwe sessie.
        s.lanes.retain(|l| !l.clips.is_empty());
        self.looper.lane = 0;
        self.looper.line.sel.clear();
        self.looper.line.fit = true;
        let [first, second, ..] = &mut s.lanes[..] else { return };
        let (one_clip, two_clip) = (&mut first.clips[0], &mut second.clips[0]);
        one_clip.gain = 0.85;
        if !m.align {
            return;
        }
        // Waar valt het refrein van elk liedje op de tijdlijn?
        let at = |c: &crate::mix::Clip, f: &Facts| match &c.content {
            Content::Audio(x) => match x.tempo {
                Tempo::Song { factor } => chorus(f, factor).map(|b| b - c.offset),
                _ => None,
            },
            _ => None,
        };
        let (Some(x), Some(y)) = (at(one_clip, &one), at(two_clip, &two)) else { return };
        line_up(one_clip, two_clip, x - y);
    }
}

/// Het tweede liedje begint `by` tellen na het eerste (of ervoor). De muziek mag kort alleen
/// beginnen; de rest van een lange aanloop valt weg.
fn line_up(one: &mut Clip, two: &mut Clip, by: f64) {
    const INTRO: f64 = 8.0 * BAR;
    let cut = |c: &mut Clip, beats: f64| {
        if beats > 0.0 && beats < c.len - BAR {
            c.offset += beats;
            c.len -= beats;
        }
    };
    if by >= 0.0 {
        cut(one, (by - INTRO).max(0.0));
        two.start = by.min(INTRO);
    } else {
        cut(two, -by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::Pattern;

    #[test]
    fn choruses_meet_and_long_intros_go() {
        let clip = || Clip::new("x", 0.0, 400.0, Content::Notes(Pattern::default()));
        // Waar tel `beat` van het liedje op de tijdlijn valt.
        let at = |c: &Clip, beat: f64| c.start + beat - c.offset;
        for (x, y) in [(64.0, 64.0), (96.0, 32.0), (160.0, 16.0), (32.0, 128.0)] {
            let (mut a, mut b) = (clip(), clip());
            line_up(&mut a, &mut b, x - y);
            assert_eq!(at(&a, x), at(&b, y));
            assert!(a.start == 0.0 && b.start >= 0.0 && b.start <= 32.0);
        }
    }
}
