//! Knoppen voor effecten (gedeeld door "Beat maken" en de piano).

use super::theme;
use crate::audio::fx::{MasterFx, TrackFx};
use eframe::egui::{self, Vec2};

fn slider(ui: &mut egui::Ui, label: &str, tip: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, fmt: impl Fn(f64) -> String + 'static) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(theme::dim(label)).on_hover_text(tip);
        ui.spacing_mut().slider_width = 96.0;
        changed = ui.add(egui::Slider::new(v, range).custom_formatter(move |x, _| fmt(x))).changed();
    });
    ui.add_space(10.0);
    changed
}

fn pct(x: f64) -> String {
    if x <= 0.001 { "uit".into() } else { format!("{:.0}%", x * 100.0) }
}

/// Effecten van één spoor. Geeft true als er iets veranderd is.
pub fn track_fx(ui: &mut egui::Ui, fx: &mut TrackFx) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (name, p) in TrackFx::presets() {
            if theme::pill(ui, name, *fx == p).clicked() && *fx != p {
                *fx = p;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 6.0);
        changed |= slider(ui, "Galm", "Hoeveel ruimte (zaal) er om de klank zit", &mut fx.reverb, 0.0..=1.0, pct);
        changed |= slider(ui, "Echo", "Herhalingen op de maat van het tempo", &mut fx.delay, 0.0..=1.0, pct);
        changed |= slider(ui, "Helderheid", "Lager = doffer en warmer (filter)", &mut fx.tone, 0.0..=1.0, |x| if x >= 0.99 { "open".into() } else { format!("{:.0}%", x * 100.0) });
        changed |= slider(ui, "Lage tonen weg", "Haalt het lage gebrom weg, handig bij een volle mix", &mut fx.lowcut, 0.0..=1.0, pct);
        changed |= slider(ui, "Vervorming", "Warmer en vetter, of echt kapot bij veel", &mut fx.drive, 0.0..=1.0, pct);
        changed |= slider(ui, "Links/rechts", "Waar de klank staat", &mut fx.pan, -1.0..=1.0, |x| {
            if x.abs() < 0.02 {
                "midden".into()
            } else if x < 0.0 {
                format!("L {:.0}", -x * 100.0)
            } else {
                format!("R {:.0}", x * 100.0)
            }
        });
    });
    changed
}

/// De gedeelde echo en galm.
pub fn master_fx(ui: &mut egui::Ui, m: &mut MasterFx) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        ui.label(theme::dim("Echotijd"));
        let names: Vec<&str> = MasterFx::DELAY_CHOICES.iter().map(|c| c.1).collect();
        let cur = MasterFx::DELAY_CHOICES.iter().position(|c| (c.0 - m.delay_beats).abs() < 1e-3).unwrap_or(2);
        if let Some(i) = theme::segmented(ui, &names, cur, &["Zestiende", "Achtste", "Gepunte achtste (klassieke echo)", "Kwart", "Gepunte kwart"]) {
            m.delay_beats = MasterFx::DELAY_CHOICES[i].0;
            changed = true;
        }
        ui.add_space(10.0);
        changed |= slider(ui, "Herhalingen", "Hoe vaak de echo terugkomt", &mut m.feedback, 0.0..=0.85, |x| format!("{:.0}%", x * 100.0));
        changed |= slider(ui, "Ruimte", "Klein kamertje of grote zaal", &mut m.room, 0.0..=1.0, |x| format!("{:.0}%", x * 100.0));
    });
    changed
}
