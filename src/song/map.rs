//! De "cover-indeling" van een liedje: in welke stukjes het geknipt is, welk stukje op welke pad
//! zit, kleuren, lichteffecten en pagina's. Automatisch gemaakt, daarna volledig aan te passen.

use crate::analysis::Analysis;
use crate::device::{Pad, Rgb, color::SECTION_PALETTE};
use crate::lights::{Direction, LightFx, Palette, Shape};
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAP_VERSION: u32 = 3;
pub const MAX_PAGES: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
    Expert,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard, Difficulty::Expert];

    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => "Makkelijk",
            Difficulty::Normal => "Normaal",
            Difficulty::Hard => "Moeilijk",
            Difficulty::Expert => "Expert",
        }
    }

    /// Hoeveel tellen één stukje duurt in "Speel het liedje".
    pub fn beats_per_slice(self) -> f64 {
        match self {
            Difficulty::Easy => 4.0,
            Difficulty::Normal => 2.0,
            Difficulty::Hard => 1.0,
            Difficulty::Expert => 0.5,
        }
    }

    pub fn slice_description(self) -> &'static str {
        match self {
            Difficulty::Easy => "1 maat per knop",
            Difficulty::Normal => "halve maat per knop",
            Difficulty::Hard => "1 tel per knop",
            Difficulty::Expert => "halve tel per knop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub start: f64,
    pub end: f64,
    pub group: usize,
    /// Index in `Analysis::sections`.
    pub section: usize,
    /// Begint dit stukje op tel 1 van een maat?
    pub downbeat: bool,
    /// 0..1, hoe hard het begin klinkt.
    pub strength: f32,
}

impl Slice {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub page: u8,
    pub pad: Pad,
    pub color: Rgb,
    /// Lichteffect(en) bij het indrukken; meerdere lagen spelen tegelijk.
    pub lights: Vec<LightFx>,
    /// Sectielabel waar deze groep bij hoort.
    pub label: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongMap {
    pub version: u32,
    pub difficulty: Difficulty,
    pub slices: Vec<Slice>,
    pub groups: Vec<Group>,
    pub pages: u8,
    /// Door de gebruiker aangepast?
    pub edited: bool,
    /// Kleur per sectielabel (aanpasbaar).
    pub label_colors: Vec<Rgb>,
}

impl SongMap {
    /// Waar een groep staat.
    pub fn group_at(&self, page: u8, pad: Pad) -> Option<usize> {
        self.groups.iter().position(|g| g.page == page && g.pad == pad)
    }

    /// Eerste stukje van een groep (wat er klinkt in vrij spelen).
    pub fn representative_slice(&self, group: usize) -> Option<usize> {
        self.slices.iter().position(|s| s.group == group)
    }

    pub fn slice_at_time(&self, t: f64) -> Option<usize> {
        self.slices.iter().position(|s| t >= s.start && t < s.end)
    }

    /// Plaats de groep `g` op een andere pad; als daar al iets staat wisselen ze van plek.
    pub fn move_group(&mut self, g: usize, page: u8, pad: Pad) {
        if let Some(other) = self.group_at(page, pad)
            && other != g {
                let (op, opad) = (self.groups[g].page, self.groups[g].pad);
                self.groups[other].page = op;
                self.groups[other].pad = opad;
            }
        self.groups[g].page = page;
        self.groups[g].pad = pad;
        self.pages = self.pages.max(page + 1);
        self.edited = true;
    }

    /// Zet een knippunt (begin van stukje `i`) op een nieuwe tijd.
    pub fn move_cut(&mut self, i: usize, t: f64) {
        if i == 0 || i >= self.slices.len() {
            return;
        }
        let lo = self.slices[i - 1].start + 0.05;
        let hi = self.slices[i].end - 0.05;
        if lo >= hi {
            return;
        }
        let t = t.clamp(lo, hi);
        self.slices[i - 1].end = t;
        self.slices[i].start = t;
        self.edited = true;
    }

    /// Knip stukje `i` in tweeën op tijd `t` (het nieuwe deel krijgt een nieuwe groep op een vrije pad).
    pub fn split_slice(&mut self, i: usize, t: f64) -> bool {
        let Some(s) = self.slices.get(i).cloned() else { return false };
        if t <= s.start + 0.05 || t >= s.end - 0.05 {
            return false;
        }
        let mut second = s.clone();
        second.start = t;
        second.downbeat = false;
        self.slices[i].end = t;
        let label = self.groups[s.group].label;
        let color = self.groups[s.group].color;
        let lights = self.groups[s.group].lights.clone();
        let (page, pad) = self.free_spot(self.groups[s.group].page).unwrap_or((0, Pad::grid(7, 7)));
        self.groups.push(Group { page, pad, color, lights, label });
        second.group = self.groups.len() - 1;
        self.slices.insert(i + 1, second);
        self.pages = self.pages.max(page + 1);
        self.edited = true;
        true
    }

    /// Voeg stukje `i` samen met het volgende.
    pub fn merge_with_next(&mut self, i: usize) -> bool {
        if i + 1 >= self.slices.len() {
            return false;
        }
        let end = self.slices[i + 1].end;
        self.slices[i].end = end;
        self.slices.remove(i + 1);
        self.remove_unused_groups();
        self.edited = true;
        true
    }

    /// Laat stukje `i` voortaan op de pad van groep `g` klinken.
    pub fn assign_slice(&mut self, i: usize, g: usize) {
        if i < self.slices.len() && g < self.groups.len() {
            self.slices[i].group = g;
            self.remove_unused_groups();
            self.edited = true;
        }
    }

    /// Geef stukje `i` een eigen, nieuwe pad. Geeft de nieuwe groep terug.
    pub fn detach_slice(&mut self, i: usize) -> Option<usize> {
        let s = self.slices.get(i)?;
        let old = &self.groups[s.group];
        let (page, pad) = self.free_spot(old.page)?;
        let g = Group { page, pad, color: old.color, lights: old.lights.clone(), label: old.label };
        self.groups.push(g);
        let new = self.groups.len() - 1;
        self.slices[i].group = new;
        self.pages = self.pages.max(page + 1);
        self.remove_unused_groups();
        self.edited = true;
        self.slices.get(i).map(|s| s.group)
    }

    pub fn remove_unused_groups(&mut self) {
        let used: Vec<bool> = (0..self.groups.len()).map(|g| self.slices.iter().any(|s| s.group == g)).collect();
        let mut remap = vec![usize::MAX; self.groups.len()];
        let mut new_groups = Vec::new();
        for (g, grp) in self.groups.iter().enumerate() {
            if used[g] {
                remap[g] = new_groups.len();
                new_groups.push(grp.clone());
            }
        }
        for s in self.slices.iter_mut() {
            s.group = remap[s.group];
        }
        self.groups = new_groups;
    }

    /// Eerste vrije pad, beginnend bij pagina `from_page`.
    pub fn free_spot(&self, from_page: u8) -> Option<(u8, Pad)> {
        for page in (from_page..MAX_PAGES).chain(0..from_page) {
            for pad in Pad::all_grid() {
                if self.group_at(page, pad).is_none() {
                    return Some((page, pad));
                }
            }
        }
        None
    }

    pub fn set_label_color(&mut self, label: usize, color: Rgb) {
        if label < self.label_colors.len() {
            self.label_colors[label] = color;
        }
        for g in self.groups.iter_mut().filter(|g| g.label == label) {
            // Lagen die de padkleur volgden, gaan mee met de nieuwe kleur.
            let old = g.color;
            for fx in g.lights.iter_mut() {
                if fx.color == old {
                    fx.color = color;
                }
                if fx.color2 == old {
                    fx.color2 = color;
                }
            }
            g.color = color;
        }
        self.edited = true;
    }

    /// Kleur van één pad veranderen; lichtlagen die de padkleur volgden gaan mee.
    pub fn set_group_color(&mut self, g: usize, color: Rgb) {
        let Some(grp) = self.groups.get_mut(g) else { return };
        let old = grp.color;
        for fx in grp.lights.iter_mut() {
            if fx.color == old {
                fx.color = color;
            }
            if fx.color2 == old {
                fx.color2 = color;
            }
        }
        grp.color = color;
        self.edited = true;
    }

    /// Alle lichtlagen van groep `from` kopiëren naar `targets` (kleuren passen zich aan elke pad aan).
    pub fn copy_lights(&mut self, from: usize, targets: &[usize]) {
        let Some(src) = self.groups.get(from).cloned() else { return };
        for &t in targets {
            if t == from || t >= self.groups.len() {
                continue;
            }
            let tc = self.groups[t].color;
            self.groups[t].lights = src
                .lights
                .iter()
                .map(|fx| {
                    let mut f = *fx;
                    if f.color == src.color {
                        f.color = tc;
                    }
                    if f.color2 == src.color {
                        f.color2 = tc;
                    }
                    f
                })
                .collect();
        }
        self.edited = true;
    }

    pub fn groups_on_page(&self, page: u8) -> impl Iterator<Item = (usize, &Group)> {
        self.groups.iter().enumerate().filter(move |(_, g)| g.page == page)
    }
}

/// Tijden waarop geknipt wordt, op basis van tellen en maten.
fn cut_times(a: &Analysis, difficulty: Difficulty) -> Vec<(f64, bool)> {
    let mut cuts: Vec<(f64, bool)> = Vec::new();
    let per = difficulty.beats_per_slice();
    for (bi, &bar_start) in a.bars.iter().enumerate() {
        let bar_end = a.bar_end(bi);
        cuts.push((bar_start, true));
        if per >= 4.0 {
            continue;
        }
        // Tellen binnen deze maat.
        let beats: Vec<f64> = a.beats.iter().copied().filter(|&b| b > bar_start + 0.02 && b < bar_end - 0.02).collect();
        let mut grid: Vec<f64> = vec![bar_start];
        grid.extend(beats);
        if per < 1.0 {
            // halve tellen: midden tussen elke twee tellen
            let mut fine = Vec::new();
            for (k, &t) in grid.iter().enumerate() {
                fine.push(t);
                let next = grid.get(k + 1).copied().unwrap_or(bar_end);
                fine.push((t + next) / 2.0);
            }
            grid = fine;
        }
        let step = (per / if per < 1.0 { 0.5 } else { 1.0 }).max(1.0) as usize;
        let step = if per < 1.0 { 1 } else { step };
        for (k, &t) in grid.iter().enumerate().skip(1) {
            if k % step == 0 {
                cuts.push((t, false));
            }
        }
    }
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    cuts.dedup_by(|x, y| (x.0 - y.0).abs() < 0.05);
    // Te korte stukjes (< 0,12 s) samenvoegen.
    let mut out: Vec<(f64, bool)> = Vec::new();
    for c in cuts {
        if let Some(last) = out.last()
            && c.0 - last.0 < 0.12 {
                continue;
            }
        out.push(c);
    }
    if out.first().is_none_or(|c| c.0 > 0.0) {
        out.insert(0, (0.0, true));
    }
    out
}

/// Maak automatisch een complete indeling voor een liedje.
pub fn generate(a: &Analysis, difficulty: Difficulty) -> SongMap {
    let cuts = cut_times(a, difficulty);
    let n_labels = a.label_count().max(1);
    let label_colors: Vec<Rgb> = (0..n_labels).map(|l| SECTION_PALETTE[l % SECTION_PALETTE.len()]).collect();

    // Stukjes + groepssleutel (label, positie binnen deze herhaling van het deel).
    let mut slices = Vec::with_capacity(cuts.len());
    let mut keys: Vec<(usize, usize)> = Vec::with_capacity(cuts.len());
    let mut section_slice_counter: HashMap<usize, usize> = HashMap::new();
    for (i, &(start, downbeat)) in cuts.iter().enumerate() {
        let end = cuts.get(i + 1).map(|c| c.0).unwrap_or(a.duration);
        if end - start < 0.03 {
            continue;
        }
        let bar = a.bar_at(start + 0.01);
        let section = a.section_at_bar(bar).unwrap_or(0);
        let label = a.sections.get(section).map(|s| s.label).unwrap_or(0);
        let pos = {
            let c = section_slice_counter.entry(section).or_insert(0);
            let p = *c;
            *c += 1;
            p
        };
        let beat = a.beat_at(start + 0.01);
        let strength = a.beat_strength.get(beat).copied().unwrap_or(0.5);
        keys.push((label, pos));
        slices.push(Slice { start, end, group: 0, section, downbeat, strength });
    }

    // Groepen: unieke sleutels in volgorde van eerste verschijning, per label gebundeld.
    let mut label_order: Vec<usize> = Vec::new();
    for (label, _) in &keys {
        if !label_order.contains(label) {
            label_order.push(*label);
        }
    }
    let mut group_of_key: HashMap<(usize, usize), usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut page: u8 = 0;
    let mut row: u8 = 0;
    for &label in &label_order {
        let mut positions: Vec<usize> = keys.iter().filter(|k| k.0 == label).map(|k| k.1).collect();
        positions.sort_unstable();
        positions.dedup();
        let rows_needed = positions.len().div_ceil(8) as u8;
        if row > 0 && row + rows_needed.min(8) > 8 {
            page += 1;
            row = 0;
        }
        let energy = a
            .sections
            .iter()
            .filter(|s| s.label == label)
            .map(|s| s.energy)
            .fold(0.0f32, f32::max);
        for (k, &pos) in positions.iter().enumerate() {
            if row >= 8 {
                page += 1;
                row = 0;
            }
            let col = (k % 8) as u8;
            let (p, r) = if page >= MAX_PAGES {
                // Meer dan 8 pagina's: pads delen (komt bijna nooit voor).
                let idx = groups.len() % 64;
                (MAX_PAGES - 1, (idx / 8) as u8)
            } else {
                (page, row)
            };
            let base = label_colors[label % label_colors.len()];
            let color = if k % 2 == 1 { base.lerp(Rgb::WHITE, 0.12).scale(0.9) } else { base };
            let first_of_bar = keys.iter().zip(&slices).find(|(kk, _)| **kk == (label, pos)).map(|(_, s)| s.downbeat).unwrap_or(false);
            let lights = vec![pick_effect(energy, first_of_bar, pos, color)];
            group_of_key.insert((label, pos), groups.len());
            groups.push(Group { page: p, pad: Pad::grid(col, r), color, lights, label });
            if col == 7 {
                row += 1;
            }
        }
        if !positions.len().is_multiple_of(8) {
            row += 1;
        }
    }
    for (s, k) in slices.iter_mut().zip(&keys) {
        s.group = group_of_key[k];
    }
    let pages = groups.iter().map(|g| g.page + 1).max().unwrap_or(1);
    SongMap { version: MAP_VERSION, difficulty, slices, groups, pages, edited: false, label_colors }
}

/// Automatische keuze van een lichteffect: rustig bij zachte delen, groot bij refreinen.
fn pick_effect(energy: f32, downbeat: bool, pos: usize, color: Rgb) -> LightFx {
    let fx = |shape: Shape| LightFx::new(shape, color);
    if pos == 0 {
        // Begin van een deel: iets groots over de hele grid.
        return if energy > 0.7 {
            LightFx { palette: Palette::Gradient, color: Rgb::WHITE, color2: color, ..fx(Shape::Flash) }
        } else {
            LightFx { size: 2.0, direction: Direction::Auto, ..fx(Shape::Sweep) }
        };
    }
    if energy > 0.8 {
        if downbeat {
            fx(Shape::Burst)
        } else if pos.is_multiple_of(3) {
            fx(Shape::Star)
        } else {
            fx(Shape::Ripple)
        }
    } else if energy > 0.55 {
        if downbeat {
            fx(Shape::Ripple)
        } else if pos.is_multiple_of(2) {
            fx(Shape::Plus)
        } else {
            fx(Shape::Sparkle)
        }
    } else if downbeat {
        fx(Shape::Ripple)
    } else {
        fx(Shape::Glow)
    }
}

// ---------- opslag ----------

pub fn map_path(key: &str, difficulty: Difficulty) -> std::path::PathBuf {
    util::sub_dir("maps").join(format!("{key}-{difficulty:?}.json"))
}

/// Laad een eerder aangepaste indeling, of maak een nieuwe.
pub fn load_or_generate(key: &str, a: &Analysis, difficulty: Difficulty) -> SongMap {
    if let Some(m) = util::load_json::<SongMap>(&map_path(key, difficulty))
        && m.version == MAP_VERSION && !m.slices.is_empty() {
            return m;
        }
    generate(a, difficulty)
}

pub fn save(key: &str, map: &SongMap) {
    let _ = util::save_json(&map_path(key, map.difficulty), map);
}

pub fn delete_saved(key: &str, difficulty: Difficulty) {
    let _ = std::fs::remove_file(map_path(key, difficulty));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis;

    fn song() -> Analysis {
        analysis::analyze(&analysis::tests::synth_song(120.0, 32, 22050))
    }

    #[test]
    fn slices_cover_whole_song() {
        let a = song();
        for d in Difficulty::ALL {
            let m = generate(&a, d);
            assert!(!m.slices.is_empty());
            assert_eq!(m.slices[0].start, 0.0);
            assert!((m.slices.last().unwrap().end - a.duration).abs() < 1e-9);
            for w in m.slices.windows(2) {
                assert!((w[0].end - w[1].start).abs() < 1e-9, "gat tussen stukjes");
            }
            // Gemiddelde lengte past bij de moeilijkheid (120 BPM → 0,5 s per tel).
            let avg = a.duration / m.slices.len() as f64;
            let expected = 0.5 * d.beats_per_slice();
            assert!((avg - expected).abs() < expected * 0.35, "{d:?}: gem {avg:.2}s, verwacht {expected:.2}s");
        }
    }

    #[test]
    fn repeated_sections_share_pads() {
        let a = song();
        let m = generate(&a, Difficulty::Normal);
        // Veel minder groepen dan stukjes, want delen herhalen zich.
        assert!(m.groups.len() * 2 <= m.slices.len(), "{} groepen, {} stukjes", m.groups.len(), m.slices.len());
        // Geen twee groepen op dezelfde plek.
        for (i, g) in m.groups.iter().enumerate() {
            for h in &m.groups[i + 1..] {
                assert!(!(g.page == h.page && g.pad == h.pad), "dubbele plek");
            }
        }
        assert!(m.pages >= 1 && m.pages <= MAX_PAGES);
    }

    #[test]
    fn editing_operations() {
        let a = song();
        let mut m = generate(&a, Difficulty::Easy);
        let n = m.slices.len();
        let mid = (m.slices[3].start + m.slices[3].end) / 2.0;
        assert!(m.split_slice(3, mid));
        assert_eq!(m.slices.len(), n + 1);
        assert!(m.merge_with_next(3));
        assert_eq!(m.slices.len(), n);
        let old = m.slices[5].start;
        m.move_cut(5, old + 0.1);
        assert!((m.slices[5].start - old - 0.1).abs() < 1e-9);
        assert!((m.slices[4].end - m.slices[5].start).abs() < 1e-9);
        let (p0, pad0) = (m.groups[0].page, m.groups[0].pad);
        let (p1, pad1) = (m.groups[1].page, m.groups[1].pad);
        m.move_group(0, p1, pad1);
        assert_eq!((m.groups[1].page, m.groups[1].pad), (p0, pad0));
        assert!(m.edited);
    }
}
