//! Zoekkiezer voor lichteffecten van een pad: ingebouwde presets, eigen presets, favorieten,
//! eigen tekeningen en (als ze al gelezen zijn) de lichten uit geïmporteerde projecten.

use super::theme::{self, icon};
use crate::device::Rgb;
use crate::lights::LayerOrder;
use crate::lights::drawing::Drawing;
use crate::lights::edge::{self, EdgeLook};
use crate::lights::fx::{LightFx, Shape};
use crate::lights::names;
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
    /// Eigen randpresets.
    pub edge_mine: &'a [(String, EdgeLook)],
    /// Effecten die al op pads van dit liedje staan: (naam, lagen).
    pub song: &'a [(String, Vec<LightFx>)],
}

/// De lichtlagen van de pads in een liedje als kiesbare effecten: per pad alle lagen samen,
/// dezelfde lagen geankerd aan die pad ("vanaf"), en bij meer lagen ook elke laag apart.
/// `skip` = groepen die nu bewerkt worden (die staan er al).
pub(super) fn song_effects(groups: &[crate::song::map::Group], skip: &[usize], pad_name: impl Fn(crate::device::Pad) -> String) -> Vec<(String, Vec<LightFx>)> {
    let mut out = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        if g.lights.is_empty() || !g.placed() || skip.contains(&i) {
            continue;
        }
        let pad = tf!("Pad {} · pagina {}", "Pad {} · page {}", pad_name(g.pad), g.page + 1);
        let what = if g.lights.len() == 1 { g.lights[0].summary() } else { crate::i18n::count(g.lights.len(), "", t!("lagen", "layers")) };
        out.push((format!("{pad} · {what}"), g.lights.clone()));
        if let Some((c, r)) = g.pad.grid_pos() {
            let anchored = g.lights.iter().map(|&fx| LightFx { anchor: r * 8 + c + 1, ..fx }).collect();
            out.push((tf!("{pad} · {what} · vanaf die pad", "{pad} · {what} · from that pad"), anchored));
        }
        if g.lights.len() > 1 {
            for (k, fx) in g.lights.iter().enumerate() {
                out.push((tf!("{pad} · laag {}: {}", "{pad} · layer {}: {}", k + 1, fx.summary()), vec![*fx]));
            }
        }
    }
    out
}

/// Lichten uit projecten: (hele clips, alleen hun randlicht), als (naam, tekening).
pub(super) type ProjectLists = (Vec<(String, u32)>, Vec<(String, u32)>);

#[derive(Clone, Copy)]
enum Source<'a> {
    Preset(&'static Preset),
    Shape(Shape),
    Layers(&'a [LightFx]),
    Favorite(&'a LightFavorite),
    Drawing(u32),
    Edge(EdgeLook),
}

/// Eén regel in de lijst.
struct Entry<'a> {
    group: &'a str,
    name: &'a str,
    source: Source<'a>,
}

impl Entry<'_> {
    fn fits(&self, query: &str) -> bool {
        // Van de vele ingebouwde presets staat de zoektekst al klaar.
        if let Source::Preset(p) = self.source {
            return p.matches_shown(query);
        }
        // Zoeken kan met de Nederlandse woorden en met die van het scherm.
        matches(query, self.name, self.group) || (crate::i18n::english() && matches(query, &names::shown(self.name), &names::shown(self.group)))
    }

    fn choice(&self) -> FxChoice {
        match self.source {
            Source::Preset(p) => FxChoice::Preset(p),
            Source::Shape(s) => FxChoice::Shape(s),
            Source::Layers(layers) => FxChoice::Layers(layers.to_vec()),
            Source::Favorite(f) => FxChoice::Favorite(f.clone()),
            Source::Drawing(id) => FxChoice::Layers(vec![LightFx::drawn(id)]),
            Source::Edge(look) => FxChoice::Layers(vec![LightFx::edge(&look)]),
        }
    }
}

/// Komt elk woord van de zoekvraag voor in de naam of de groep?
pub(super) fn matches(query: &str, name: &str, group: &str) -> bool {
    let hay = format!("{} {}", name.to_lowercase(), group.to_lowercase());
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

fn entries<'a>(src: &FxSources<'a>, projects: &'a [(String, u32)], edge_projects: &'a [(String, u32)]) -> Vec<Entry<'a>> {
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
    for shape in Shape::ALL {
        out.push(Entry { group: "Basisvormen", name: shape.name(), source: Source::Shape(shape) });
    }
    // Effecten die al op andere pads staan.
    for (name, layers) in src.song {
        out.push(Entry { group: "Van andere pads", name, source: Source::Layers(layers) });
    }
    // Randlicht als lichtlaag: start bij een druk op de pad.
    for (name, look) in src.edge_mine {
        out.push(Entry { group: "Randlicht · mijn presets", name, source: Source::Edge(*look) });
    }
    for (name, look) in edge::presets() {
        out.push(Entry { group: "Randlicht", name, source: Source::Edge(look) });
    }
    for (name, id) in edge_projects {
        out.push(Entry { group: "Randlicht uit projecten", name, source: Source::Drawing(*id) });
    }
    for (name, id) in projects {
        out.push(Entry { group: "Uit projecten", name, source: Source::Drawing(*id) });
    }
    for cat in presets::Category::PATTERNS.into_iter().chain(presets::Category::CLASSIC) {
        for p in presets::all().iter().filter(|p| p.category == cat) {
            out.push(Entry { group: cat.name(), name: &p.name, source: Source::Preset(p) });
        }
    }
    out
}

/// Een zoekbare lijst onder `resp` (een knop). Geeft de keuze terug zodra er op een regel
/// geklikt is; de lijst sluit dan.
pub(super) fn fx_search_popup(resp: &egui::Response, src: &FxSources<'_>, load_projects: impl FnOnce() -> Option<ProjectLists>) -> Option<FxChoice> {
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
            let edit = ui.add(egui::TextEdit::singleline(&mut query).hint_text(t!("Effect of tekening zoeken", "Search effects and drawings")).desired_width(f32::INFINITY));
            if resp.clicked() {
                edit.request_focus();
            }
        });
        ui.data_mut(|d| d.insert_temp(key, query.clone()));
        let projects = load_projects();
        if projects.is_none() {
            ui.label(theme::small_label(t!("Lichten uit projecten worden geladen…", "Loading lights from projects…")));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.separator();
        let (lights, edges) = projects.unwrap_or_default();
        let all = entries(src, &lights, &edges);
        let lower = query.to_lowercase();
        // De tekst mag nooit over twee regels: zo blijft de lijst rustig.
        let hits: Vec<&Entry<'_>> = all.iter().filter(|e| e.fits(&lower)).collect();
        if hits.is_empty() {
            ui.label(theme::small_label(t!("Niets gevonden", "Nothing found")));
            return;
        }
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            let mut group = "";
            for e in hits.iter().take(MAX_SHOWN) {
                if e.group != group {
                    group = e.group;
                    ui.add_space(4.0);
                    ui.label(theme::overline(&names::shown(group)));
                }
                let name = match e.source {
                    Source::Preset(p) => names::preset(p),
                    Source::Shape(_) | Source::Edge(_) => names::shown(e.name),
                    _ => e.name.into(),
                };
                if ui.add(egui::Button::selectable(false, name.as_ref()).truncate()).clicked() {
                    out = Some(e.choice());
                    ui.close();
                }
            }
            if hits.len() > MAX_SHOWN {
                ui.label(theme::small_label(tf!("Nog {} treffers; typ verder om te verfijnen", "{} more results; keep typing to narrow it down", hits.len() - MAX_SHOWN)));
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
    fn effects_of_other_pads_can_be_picked_also_anchored_to_that_pad() {
        use crate::device::Pad;
        use crate::song::map::Group;
        let ring = LightFx::new(Shape::Ripple, Rgb::GREEN);
        let dot = LightFx::new(Shape::Dot, Rgb::RED);
        let g = |pad, lights| Group { page: 0, pad, color: Rgb::WHITE, lights, light_order: LayerOrder::Together, label: 0, glow: Default::default() };
        let groups = [g(Pad::grid(2, 5), vec![ring, dot]), g(Pad::grid(0, 0), vec![dot]), g(Pad::grid(1, 1), vec![])];
        let list = song_effects(&groups, &[1], |p| format!("{:?}", p.grid_pos().unwrap()));
        // Pad 0 (de bewerkte, overgeslagen) en de lege pad doen niet mee.
        assert!(list.iter().all(|(n, _)| n.contains("(2, 5)")));
        let all = list.iter().find(|(n, _)| n.ends_with("2 lagen")).unwrap();
        assert_eq!(all.1, vec![ring, dot]);
        let anchored = list.iter().find(|(n, _)| n.ends_with("vanaf die pad")).unwrap();
        assert!(anchored.1.iter().all(|fx| fx.anchor_pos() == Some((2.0, 5.0))));
        assert_eq!(LightFx { anchor: 0, ..anchored.1[0] }, ring, "verder precies hetzelfde effect");
        assert_eq!(list.iter().filter(|(n, _)| n.contains("laag ")).count(), 2);
    }

    #[test]
    fn drawings_and_presets_are_found() {
        let d = Drawing::new("Mijn kruis");
        let favorite = LightFavorite { name: "Eigen sweep".into(), layers: vec![LightFx { speed: 1.01, ..LightFx::new(Shape::Sweep, Rgb::RED) }], order: Default::default() };
        let own_edge = [("Mijn rand".to_string(), EdgeLook::default())];
        let song = [("Pad 3,4 · pagina 1 · Ring".to_string(), vec![LightFx::new(Shape::Ripple, Rgb::GREEN)])];
        let src = FxSources { mine: &[], favorites: std::slice::from_ref(&favorite), drawings: std::slice::from_ref(&d), edge_mine: &own_edge, song: &song };
        let projects = [("Somebody · intro".into(), 7)];
        let edge_projects = [("Somebody · intro · rand".into(), 8)];
        let list = entries(&src, &projects, &edge_projects);
        let other = list.iter().find(|e| e.group == "Van andere pads").unwrap();
        assert_eq!(other.choice().layers(Rgb::BLUE), song[0].1, "precies hetzelfde effect");
        // Randlicht als lichtlaag: ingebouwd, eigen en uit projecten.
        let rand = list.iter().find(|e| e.group == "Randlicht" && e.name == "Looplicht").unwrap();
        let FxChoice::Layers(l) = rand.choice() else { panic!() };
        assert_eq!(l[0].shape, Shape::Edge);
        assert_eq!(l[0].edge_anim, edge::EdgeAnim::Chase);
        assert!(list.iter().any(|e| e.group == "Randlicht · mijn presets"));
        let p = list.iter().find(|e| e.group == "Randlicht uit projecten").unwrap();
        let FxChoice::Layers(l) = p.choice() else { panic!() };
        assert_eq!(l[0].drawing, 8);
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
