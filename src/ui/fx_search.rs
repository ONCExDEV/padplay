//! Zoekkiezer voor lichteffecten van een pad: ingebouwde presets, eigen presets, favorieten,
//! eigen tekeningen en (als ze al gelezen zijn) de lichten uit geïmporteerde projecten.

use super::theme::{self, icon};
use crate::device::Rgb;
use crate::lights::LayerOrder;
use crate::lights::drawing::Drawing;
use crate::lights::fx::{LightFx, Shape};
use crate::lights::presets::{self, LightFavorite, Preset, UserPreset};
use eframe::egui::{self, RichText};

/// Hoeveel treffers de lijst hoogstens toont (de rest: verder typen).
const MAX_SHOWN: usize = 400;

/// Wat er gekozen is.
pub(super) enum FxChoice {
    /// Ingebouwde preset: de kleur komt van de pad.
    Preset(&'static Preset),
    Shape(Shape),
    /// Vaste lagen (eigen preset, favoriet of tekening).
    Layers(Vec<LightFx>),
    Favorite(LightFavorite),
}

impl FxChoice {
    /// De lagen voor een pad met kleur `pad`.
    pub(super) fn layers(&self, pad: Rgb) -> Vec<LightFx> {
        match self {
            FxChoice::Preset(p) => p.apply_all(pad),
            FxChoice::Shape(s) => vec![LightFx::new(*s, pad)],
            FxChoice::Layers(l) => l.clone(),
            FxChoice::Favorite(f) => f.layers.clone(),
        }
    }

    pub(super) fn order(&self) -> Option<LayerOrder> {
        if let Self::Favorite(f) = self { Some(f.order) } else { None }
    }
}

/// Waar de kiezer uit zoekt.
pub(super) struct FxSources<'a> {
    pub mine: &'a [UserPreset],
    pub favorites: &'a [LightFavorite],
    pub drawings: &'a [Drawing],
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Preset(&'static Preset),
    Shape(Shape),
    Layers(&'a [LightFx]),
    Favorite(&'a LightFavorite),
    Drawing(u32),
}

/// Eén regel in de lijst.
struct Entry<'a> {
    group: &'a str,
    name: &'a str,
    source: Source<'a>,
}

impl Entry<'_> {
    fn choice(&self) -> FxChoice {
        match self.source {
            Source::Preset(p) => FxChoice::Preset(p),
            Source::Shape(s) => FxChoice::Shape(s),
            Source::Layers(layers) => FxChoice::Layers(layers.to_vec()),
            Source::Favorite(f) => FxChoice::Favorite(f.clone()),
            Source::Drawing(id) => FxChoice::Layers(vec![LightFx::drawn(id)]),
        }
    }
}

/// Komt elk woord van de zoekvraag voor in de naam of de groep?
pub(super) fn matches(query: &str, name: &str, group: &str) -> bool {
    let hay = format!("{} {}", name.to_lowercase(), group.to_lowercase());
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

fn entries<'a>(src: &FxSources<'a>, projects: &'a [(String, u32)]) -> Vec<Entry<'a>> {
    let mut out = Vec::new();
    for d in src.drawings {
        out.push(Entry { group: "Mijn tekeningen", name: &d.name, source: Source::Drawing(d.id) });
    }
    for u in src.mine {
        out.push(Entry { group: "Mijn presets", name: &u.name, source: Source::Layers(std::slice::from_ref(&u.fx)) });
    }
    for f in src.favorites {
        if !f.layers.is_empty() {
            out.push(Entry { group: "Favorieten", name: &f.name, source: Source::Favorite(f) });
        }
    }
    for (name, id) in projects {
        out.push(Entry { group: "Uit projecten", name, source: Source::Drawing(*id) });
    }
    for shape in Shape::ALL {
        out.push(Entry { group: "Basisvormen", name: shape.name(), source: Source::Shape(shape) });
    }
    for cat in presets::Category::ALL {
        for p in presets::all().iter().filter(|p| p.category == cat) {
            out.push(Entry { group: cat.name(), name: &p.name, source: Source::Preset(p) });
        }
    }
    out
}

/// Een zoekbare lijst onder `resp` (een knop). Geeft de keuze terug zodra er op een regel
/// geklikt is; de lijst sluit dan.
pub(super) fn fx_search_popup(resp: &egui::Response, src: &FxSources<'_>, load_projects: impl FnOnce() -> Option<Vec<(String, u32)>>) -> Option<FxChoice> {
    let popup = egui::Popup::from_toggle_button_response(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let key = popup.get_id().with("query");
    if resp.clicked() {
        resp.ctx.data_mut(|d| d.insert_temp(key, String::new()));
    }
    let mut out = None;
    popup.show(|ui| {
        ui.set_width(300.0);
        let mut query: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::SEARCH).color(theme::FAINT()));
            let edit = ui.add(egui::TextEdit::singleline(&mut query).hint_text("Effect of tekening zoeken").desired_width(f32::INFINITY));
            if resp.clicked() {
                edit.request_focus();
            }
        });
        ui.data_mut(|d| d.insert_temp(key, query.clone()));
        let projects = load_projects();
        if projects.is_none() {
            ui.label(theme::small_label("Lichten uit projecten worden geladen…"));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.separator();
        let all = entries(src, projects.as_deref().unwrap_or_default());
        let hits: Vec<&Entry<'_>> = all.iter().filter(|e| matches(&query, e.name, e.group)).collect();
        if hits.is_empty() {
            ui.label(theme::small_label("Niets gevonden"));
            return;
        }
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            let mut group = "";
            for e in hits.iter().take(MAX_SHOWN) {
                if e.group != group {
                    group = e.group;
                    ui.add_space(4.0);
                    ui.label(theme::overline(group));
                }
                if ui.selectable_label(false, e.name).clicked() {
                    out = Some(e.choice());
                    ui.close();
                }
            }
            if hits.len() > MAX_SHOWN {
                ui.label(theme::small_label(format!("Nog {} treffers; typ verder om te verfijnen", hits.len() - MAX_SHOWN)));
            }
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_must_match_name_or_group() {
        assert!(matches("", "Ring", "Ringen"));
        assert!(matches("ring", "Dubbele ring", "Ringen"));
        assert!(matches("tekening ster", "Ster", "Mijn tekeningen"));
        assert!(!matches("ring blauw", "Dubbele ring", "Ringen"));
    }

    #[test]
    fn drawings_and_presets_are_found() {
        let d = Drawing::new("Mijn kruis");
        let favorite = LightFavorite { name: "Eigen sweep".into(), layers: vec![LightFx { speed: 1.01, ..LightFx::new(Shape::Sweep, Rgb::RED) }], order: Default::default() };
        let src = FxSources { mine: &[], favorites: std::slice::from_ref(&favorite), drawings: std::slice::from_ref(&d) };
        let projects = [("Somebody · intro".into(), 7)];
        let list = entries(&src, &projects);
        assert!(list.iter().any(|e| e.name == "Mijn kruis" && e.group == "Mijn tekeningen"));
        assert!(list.iter().any(|e| e.group == "Uit projecten"));
        assert_eq!(list.iter().filter(|e| matches!(e.source, Source::Preset(_))).count(), presets::all().len());
        let kruis = list.iter().find(|e| e.name == "Mijn kruis").unwrap();
        let FxChoice::Layers(l) = kruis.choice() else { panic!() };
        assert_eq!(l[0].drawing, d.id);
        let saved = list.iter().find(|e| e.group == "Favorieten").unwrap();
        assert_eq!(saved.choice().layers(Rgb::BLUE), favorite.layers);
    }
}
