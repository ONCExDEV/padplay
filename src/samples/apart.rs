//! Een beat uit elkaar halen: kick, snare, hi-hat en percussie van dezelfde maat elk op hun eigen pad.
//! Samen klinken ze als de hele beat. De groep ligt als één kolom in de rijen waar die soorten al liggen,
//! met zo mogelijk een lege kolom tussen de groep en de losse klanken.

use super::{Board, Cat, SamplePad, from_bottom};
use crate::device::Pad;
use crate::mix::Source;
use crate::song::parts::{Info, Part, WAVE_RATE};

const KINDS: [Cat; 4] = [Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc];

impl SamplePad {
    /// Een stuk van een uit elkaar gehaalde beat?
    pub fn is_part(&self) -> bool {
        self.set > 0 && self.cat.is_some_and(|c| c.kind().is_some())
    }

    /// Hetzelfde stuk van hetzelfde liedje; zulke lussen passen altijd precies op elkaar.
    pub fn same_piece(&self, o: &SamplePad) -> bool {
        self.source.song_key().is_some() && self.source.song_key() == o.source.song_key() && (self.start - o.start).abs() < 1e-6 && (self.end - o.end).abs() < 1e-6
    }

    /// Stopt de ander als deze begint? Een hele beat en zijn eigen delen nooit samen; delen van
    /// verschillende beats wel, zolang het niet twee keer dezelfde drum is.
    pub fn cuts(&self, o: &SamplePad) -> bool {
        if self.is_part() && o.is_part() {
            return self.cat == o.cat && self.choke > 0 && self.choke == o.choke;
        }
        let whole_and_part = self.set > 0 && self.set == o.set;
        whole_and_part || self.choke > 0 && self.choke == o.choke
    }
}

impl Board {
    /// De delen van deze beat, als hij uit elkaar gehaald is.
    pub fn parts_of(&self, whole: &SamplePad) -> Vec<Pad> {
        self.pads.iter().filter(|p| whole.set > 0 && p.set == whole.set && p.is_part()).map(|p| p.pad).collect()
    }

    /// Elke uit elkaar gehaalde beat als vak om de pads heen (linksonder, rechtsboven).
    pub fn sets(&self) -> Vec<(Pad, Pad)> {
        let mut ids: Vec<u32> = self.pads.iter().filter(|p| p.is_part()).map(|p| p.set).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut out = Vec::new();
        for id in ids {
            let mut mine: Vec<Pad> = self.pads.iter().filter(|p| p.set == id && p.is_part()).map(|p| p.pad).collect();
            mine.sort_by_key(|p| (p.x, p.y));
            let span = |f: fn(&Pad) -> u8| (mine.iter().map(f).min().unwrap_or(1), mine.iter().map(f).max().unwrap_or(1));
            let ((x0, x1), (y0, y1)) = (span(|p| p.x), span(|p| p.y));
            // Eén vak als er niets anders tussen ligt; een drum die in deze beat niet klinkt laat een gaatje.
            let others = self.pads.iter().any(|p| !mine.contains(&p.pad) && (x0..=x1).contains(&p.pad.x) && (y0..=y1).contains(&p.pad.y));
            if !others && (x0 == x1 || y0 == y1 || usize::from(x1 - x0 + 1) * usize::from(y1 - y0 + 1) == mine.len()) {
                out.push((Pad::new(x0, y0), Pad::new(x1, y1)));
            } else {
                out.extend(mine.chunk_by(|a, b| a.x == b.x && a.y + 1 == b.y).map(|c| (c[0], c[c.len() - 1])));
            }
        }
        out
    }

    /// De beat op pad `i` uit elkaar halen. Geeft de nieuwe pads, van kick tot percussie.
    pub fn pull_apart(&mut self, i: usize, info: Option<&Info>) -> Result<Vec<Pad>, String> {
        let whole = self.pads[i].clone();
        let kinds: Vec<Cat> = KINDS.into_iter().filter(|c| sounds(&whole, *c, info)).collect();
        match kinds[..] {
            [] => return Err(t!("In deze beat klinkt niets om uit elkaar te halen", "There is nothing in this beat to take apart").into()),
            [one] => return Err(tf!("In deze beat klinkt alleen de {}", "This beat only has the {}", one.name().to_lowercase())),
            _ => {}
        }
        let spots = self.spots(&kinds).ok_or_else(|| tf!("Er zijn {} lege pads nodig. Haal eerst iets van de Launchpad", "You need {} empty pads. Clear some pads first", kinds.len()))?;
        let set = self.pads.iter().map(|p| p.set).max().unwrap_or(0) + 1;
        self.pads[i].set = set;
        let tag = tag(&whole.name);
        for (c, pad) in kinds.iter().zip(&spots) {
            let mut p = SamplePad { pad: *pad, name: format!("{tag} {}", c.short().to_lowercase()), color: c.color(), cat: Some(*c), set, ..whole.clone() };
            match (&whole.beat, c.kind()) {
                (Some(b), Some(k)) => p.beat = Some(b.only(k.index())),
                _ => p.source.set_parts(&[c.own_part(true)]),
            }
            self.put(p);
        }
        Ok(spots)
    }

    /// De delen weer weghalen; de hele beat blijft. Geeft de pads die leeg zijn geworden.
    pub fn put_together(&mut self, set: u32) -> Vec<Pad> {
        let gone: Vec<Pad> = self.pads.iter().filter(|p| p.set == set && p.is_part()).map(|p| p.pad).collect();
        self.pads.retain(|p| !gone.contains(&p.pad));
        self.pads.iter_mut().filter(|p| p.set == set).for_each(|p| p.set = 0);
        gone
    }

    /// Een zelfgemaakte beat is veranderd: zijn delen veranderen mee, en een soort die er nieuw bij is
    /// krijgt ook een pad.
    pub fn follow_beat(&mut self, i: usize) {
        let whole = self.pads[i].clone();
        let Some(beat) = whole.beat.as_ref().filter(|_| !self.parts_of(&whole).is_empty()) else { return };
        for c in KINDS {
            let Some(k) = c.kind().map(|k| k.index()) else { continue };
            if let Some(p) = self.pads.iter_mut().find(|p| p.set == whole.set && p.cat == Some(c)) {
                p.beat = Some(beat.only(k));
            } else if beat.sounds(k)
                && let Some(pad) = self.spots(&[c]).map(|s| s[0])
            {
                let name = format!("{} {}", tag(&whole.name), c.short().to_lowercase());
                self.put(SamplePad { pad, name, color: c.color(), cat: Some(c), beat: Some(beat.only(k)), ..whole.clone() });
            }
        }
    }

    /// Lege pads voor een groep. Het liefst één kolom waarin elke soort in zijn eigen rij ligt, met lucht
    /// ernaast; anders een kolom, een rij, een blok, en als het echt niet anders kan losse pads.
    fn spots(&self, kinds: &[Cat]) -> Option<Vec<Pad>> {
        let n = kinds.len();
        let free = |x: usize, y: usize| x < 8 && y < 8 && self.at(from_bottom(x as u8, y as u8)).is_none();
        let line = |y: usize| self.pads.iter().filter(move |p| p.pad.y == from_bottom(0, y as u8).y);
        // De rijen waar alleen deze soort ligt; is hij er nog niet, dan zijn vaste rij als die leeg is.
        let rows = |c: Cat| -> Vec<usize> {
            let own: Vec<usize> = (0..8).filter(|y| line(*y).next().is_some() && line(*y).all(|p| Cat::of(p) == Some(c))).collect();
            if own.is_empty() && line(c as usize).next().is_none() { vec![c as usize] } else { own }
        };
        let own: Vec<Vec<usize>> = kinds.iter().map(|c| rows(*c)).collect();
        let in_rows = (0..8).filter_map(|x| own.iter().map(|r| r.iter().find(|y| free(x, **y)).map(|y| (x, *y))).collect::<Option<Vec<_>>>());
        let run = |w: usize, h: usize| {
            (0..8)
                .flat_map(move |y| (0..8).map(move |x| (x, y)))
                .map(move |(x, y)| (0..n).map(|i| (x + i % w, y + i / w)).collect::<Vec<_>>())
                .filter(move |v| h * w >= n && v.iter().all(|(x, y)| free(*x, *y)))
        };
        let loose = |v: &[(usize, usize)]| {
            let near = |(x, y): (usize, usize)| [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
            let taken = |(x, y): (usize, usize)| x < 8 && y < 8 && self.at(from_bottom(x as u8, y as u8)).is_some_and(|i| !self.pads[i].is_part());
            v.iter().flat_map(|c| near(*c)).filter(|c| taken(*c)).count()
        };
        // Per vorm: eerst waar er lucht omheen zit, dan van links naar rechts en van onder naar boven.
        let best = |all: Vec<Vec<(usize, usize)>>| all.into_iter().min_by_key(|v| (loose(v) * 2 > n, v[0].0, v[0].1));
        let found = best(in_rows.collect()).or_else(|| best(run(1, n).collect())).or_else(|| best(run(n, 1).collect())).or_else(|| best(run(2, 2).collect())).or_else(|| {
            let any: Vec<_> = (0..64).map(|i| (i % 8, i / 8)).filter(|(x, y)| free(*x, *y)).take(n).collect();
            (any.len() == n).then_some(any)
        })?;
        Some(found.into_iter().map(|(x, y)| from_bottom(x as u8, y as u8)).collect())
    }
}

/// Klinkt deze soort in de beat?
fn sounds(p: &SamplePad, c: Cat, info: Option<&Info>) -> bool {
    let Some(kind) = c.kind() else { return false };
    if let Some(b) = &p.beat {
        return b.sounds(kind.index());
    }
    let Some(info) = info else { return false };
    // Een tikje eerder: een klap net voor de streep hoort bij de volgende maat.
    let hit = info.hits.iter().any(|h| h.kind == kind && h.strength > 0.1 && h.time >= p.start - 0.03 && h.time < p.end - 0.03);
    // Zonder herkende klap alleen als hij toch duidelijk meeklinkt; een restje van een andere drum telt niet.
    let level = |part: Part| {
        let w = info.wave(part);
        let at = |t: f64| ((t.max(0.0) * WAVE_RATE) as usize).min(w.len());
        w[at(p.start)..at(p.end).max(at(p.start))].iter().sum::<f32>()
    };
    hit || level(c.own_part(true)) > 0.25 * level(Part::Drums).max(0.01)
}

/// Korte naam van de beat, voor op de pads: "Beat 1" wordt "B1".
fn tag(name: &str) -> String {
    let n = name.trim();
    match n.rsplit_once(' ') {
        Some((word, nr)) if !nr.is_empty() && nr.chars().all(|c| c.is_ascii_digit()) => format!("{}{nr}", word.chars().next().unwrap_or('B').to_uppercase()),
        _ => n.chars().take(6).collect::<String>().trim().to_string(),
    }
}

/// Kan deze pad uit elkaar, of een beat ervan gemaakt worden? Alleen de drums van een liedje.
pub fn is_beat(p: &SamplePad) -> bool {
    Cat::of(p) == Some(Cat::Beat) && matches!(&p.source, Source::Song { parts, .. } if parts[..] == [Part::Drums])
}

#[cfg(test)]
mod tests {
    use super::super::beat::Beat;
    use super::super::beat::tests::song;
    use super::super::lay::Area;
    use super::*;
    use crate::analysis::stems::DrumKind;
    use std::path::Path;

    fn pad(x: u8, y: u8, cat: Cat) -> SamplePad {
        SamplePad { pad: from_bottom(x, y), cat: Some(cat), name: format!("{} {}", cat.short(), x + 1), source: Source::song("k", Path::new("a.mp3"), &[cat.own_part(true)]), ..SamplePad::blank() }
    }

    fn whole(x: u8, y: u8) -> SamplePad {
        SamplePad { start: 4.0, end: 6.0, mode: super::super::PadMode::Loop, choke: 2, ..pad(x, y, Cat::Beat) }
    }

    /// Zoals PadPlay een liedje neerlegt: kick, snare, hi-hat, percussie en beats elk op hun rij.
    fn board() -> Board {
        let mut pads = Vec::new();
        for (cat, n) in [(Cat::Kick, 4), (Cat::Snare, 2), (Cat::HiHat, 4), (Cat::Perc, 5), (Cat::Bass, 8), (Cat::Melody, 8), (Cat::Vocals, 8)] {
            pads.extend((0..n).map(|x| pad(x, cat as u8, cat)));
        }
        pads.extend((0..4).map(|x| whole(x, 4)));
        Board { pads, ..Default::default() }
    }

    fn at(v: &[Pad]) -> Vec<(u8, u8)> {
        v.iter().map(|p| (p.x - 1, p.y - 1)).collect()
    }

    fn pull(b: &mut Board, x: u8) -> Vec<Pad> {
        let i = b.at(from_bottom(x, 4)).unwrap();
        b.pull_apart(i, Some(&song().0)).unwrap()
    }

    #[test]
    fn every_beat_becomes_a_column_in_the_rows_of_its_drums() {
        let mut b = board();
        let before = b.pads.clone();
        // Een lege kolom tussen de losse klanken en de groep; de volgende beats sluiten aan.
        assert_eq!(at(&pull(&mut b, 0)), [(5, 0), (5, 1), (5, 2)]);
        assert_eq!(at(&pull(&mut b, 1)), [(6, 0), (6, 1), (6, 2)]);
        assert_eq!(at(&pull(&mut b, 2)), [(7, 0), (7, 1), (7, 2)]);
        // Pas als het vol raakt, gaat de lege kolom op.
        assert_eq!(at(&pull(&mut b, 3)), [(4, 0), (4, 1), (4, 2)]);
        assert_eq!((b.sets().len(), b.pads.len()), (4, before.len() + 12));
        // Wat er lag, ligt er nog precies zo (alleen weet de beat nu dat hij delen heeft).
        for p in &before {
            let mut now = b.pads[b.at(p.pad).unwrap()].clone();
            now.set = 0;
            assert_eq!(now, *p);
        }
    }

    #[test]
    fn the_parts_are_the_same_piece_on_their_own_tracks() {
        let mut b = board();
        let spots = pull(&mut b, 0);
        let parts: Vec<&SamplePad> = spots.iter().map(|p| &b.pads[b.at(*p).unwrap()]).collect();
        let w = &b.pads[b.at(from_bottom(0, 4)).unwrap()];
        for (p, part) in parts.iter().zip([Part::Kick, Part::Snare, Part::Hats]) {
            assert!(p.is_part() && p.same_piece(w) && p.mode == w.mode && p.gain == w.gain, "{p:?}");
            assert!(matches!(&p.source, Source::Song { parts, .. } if parts[..] == [part]));
        }
        assert_eq!(parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B1 kick", "B1 snare", "B1 hat"]);
        assert_eq!(b.parts_of(w), spots);
        // Bij elkaar halen: precies het bord van ervoor.
        let set = w.set;
        assert_eq!(b.put_together(set), spots);
        assert_eq!(b, board());
    }

    #[test]
    fn parts_play_together_but_never_with_their_whole_beat() {
        let mut b = board();
        let (one, two) = (pull(&mut b, 0), pull(&mut b, 1));
        let get = |p: Pad| &b.pads[b.at(p).unwrap()];
        let (w1, w2) = (get(from_bottom(0, 4)), get(from_bottom(1, 4)));
        for p in &one {
            assert!(get(*p).cuts(w1) && w1.cuts(get(*p)) && w2.cuts(get(*p)) && get(*p).cuts(w2));
            for q in one.iter().filter(|q| *q != p) {
                assert!(!get(*p).cuts(get(*q)), "delen klinken samen");
            }
        }
        assert!(get(one[0]).cuts(get(two[0])), "één kick tegelijk");
        assert!(!get(one[0]).cuts(get(two[2])), "kick van de een met de hi-hat van de ander mag");
        assert!(!get(one[0]).cuts(get(from_bottom(0, 0))), "losse klanken blijven klinken");
    }

    #[test]
    fn it_finds_room_or_says_so() {
        // Alle drumrijen vol: dan een kolom ergens anders, en anders een rij.
        let mut b = board();
        b.pads.retain(|p| p.pad.y - 1 < 4 || Cat::of(p) == Some(Cat::Beat));
        for y in 0..4 {
            for x in 0..8 {
                if b.at(from_bottom(x, y)).is_none() {
                    b.put(pad(x, y, Cat::ALL[y as usize]));
                }
            }
        }
        let spots = at(&pull(&mut b, 0));
        assert!(spots.iter().all(|s| s.0 == spots[0].0) && spots.windows(2).all(|w| w[1].1 == w[0].1 + 1), "kolom: {spots:?}");
        // Nog maar twee pads vrij: niets verandert.
        let mut full = Board { pads: vec![whole(0, 0)], ..Default::default() };
        full.pads.extend((1..62).map(|i| pad(i % 8, i / 8, Cat::Vocals)));
        let same = full.clone();
        assert!(full.pull_apart(0, Some(&song().0)).unwrap_err().contains("3 lege pads"));
        assert_eq!(full, same);
        // Precies genoeg: dan die, ook als ze los van elkaar liggen.
        full.pads.retain(|p| p.pad != from_bottom(4, 3));
        assert_eq!(full.pull_apart(0, Some(&song().0)).unwrap().len(), 3);
        assert_eq!(full.pads.len(), 64);
    }

    #[test]
    fn a_group_is_one_box_unless_something_lies_in_between() {
        let part = |x, y, cat| SamplePad { set: 1, ..pad(x, y, cat) };
        let mut b = Board { pads: vec![part(5, 0, Cat::Kick), part(5, 2, Cat::HiHat)], ..Default::default() };
        let q = from_bottom;
        assert_eq!(b.sets(), [(q(5, 0), q(5, 2))], "geen snare: toch één groep");
        b.put(pad(5, 1, Cat::Snare));
        assert_eq!(b.sets(), [(q(5, 0), q(5, 0)), (q(5, 2), q(5, 2))]);
        b.pads = vec![part(0, 0, Cat::Kick), part(1, 0, Cat::Snare), part(0, 1, Cat::HiHat), part(1, 1, Cat::Perc)];
        assert_eq!(b.sets(), [(q(0, 0), q(1, 1))]);
        // Schuin uit elkaar: geen groot vak om lege pads heen.
        b.pads = vec![part(0, 0, Cat::Kick), part(3, 4, Cat::Snare)];
        assert_eq!(b.sets().len(), 2);
        assert!(Board::default().sets().is_empty());
    }

    #[test]
    fn a_leftover_of_another_drum_gets_no_pad() {
        let (mut info, _) = song();
        info.hits.retain(|h| h.kind != DrumKind::Snare);
        // Het snarespoor: alleen wat er van de kick doorheen lekt.
        info.waves[5] = info.waves[4].iter().map(|v| v * 0.1).collect();
        let mut b = board();
        let i = b.at(from_bottom(0, 4)).unwrap();
        assert_eq!(at(&b.pull_apart(i, Some(&info)).unwrap()), [(5, 0), (5, 2)]);
    }

    #[test]
    fn a_beat_of_your_own_comes_apart_too() {
        let (info, _) = song();
        let mut beat = Beat::of(&info, (4.0, 6.0), 1);
        let mut b = Board { pads: vec![SamplePad { beat: Some(beat.clone()), ..whole(0, 4) }], ..Default::default() };
        assert_eq!(at(&b.pull_apart(0, None).unwrap()), [(0, 0), (0, 1), (0, 2)]);
        // De snare verandert: alleen het snaredeel verandert mee.
        let old: Vec<SamplePad> = b.pads.clone();
        beat.set(1, 0, true);
        b.pads[0].beat = Some(beat.clone());
        b.follow_beat(0);
        let part = |b: &Board, c: Cat| b.pads.iter().find(|p| p.is_part() && p.cat == Some(c)).cloned();
        assert_eq!(part(&b, Cat::Snare).unwrap().beat, Some(beat.only(DrumKind::Snare.index())));
        assert_eq!(part(&b, Cat::Kick), old.iter().find(|p| p.cat == Some(Cat::Kick)).cloned());
        assert_eq!(b.pads.len(), 4);
        // Zonder hi-hat gemaakt en die er later bij gezet: dan komt er een pad bij.
        let mut less = beat.clone();
        (0..16).for_each(|s| less.set(2, s, false));
        let mut b = Board { pads: vec![SamplePad { beat: Some(less), ..whole(0, 4) }], ..Default::default() };
        assert_eq!(b.pull_apart(0, None).unwrap().len(), 2);
        b.pads[0].beat = Some(beat);
        b.follow_beat(0);
        assert_eq!(part(&b, Cat::HiHat).unwrap().pad, from_bottom(0, 2));
    }

    #[test]
    fn one_drum_cannot_come_apart() {
        let (mut info, _) = song();
        info.hits.retain(|h| h.kind == DrumKind::Kick);
        (5..8).for_each(|k| info.waves[k].fill(0.0));
        let mut b = board();
        let i = b.at(from_bottom(0, 4)).unwrap();
        assert_eq!(b.pull_apart(i, Some(&info)), Err("In deze beat klinkt alleen de kick".into()));
        assert_eq!(b, board());
    }

    #[test]
    fn own_beats_survive_a_new_layout() {
        let (info, _) = song();
        let beat = Beat::of(&info, (4.0, 6.0), 1);
        let mut b = Board { pads: vec![SamplePad { beat: Some(beat), ..whole(4, 4) }, whole(0, 4)], ..Default::default() };
        // Zijn plek is nodig: hij schuift op naar een vrije pad in de rij met beats.
        b.lay(Area::Whole, (0..5).map(|x| whole(x, 4)).collect());
        assert_eq!(b.pads.len(), 6);
        assert_eq!(b.pads.iter().find(|p| p.beat.is_some()).unwrap().pad, from_bottom(5, 4));
    }

    /// Op echte liedjes: `PADPLAY_DATA_DIR=... cargo test real_beats -- --ignored --nocapture`.
    #[test]
    #[ignore = "heeft gesplitste liedjes en borden nodig"]
    fn real_beats_come_apart_and_back_together() {
        use super::super::{list, render_pad};
        use crate::mix::{Grid, SourceCache};
        let (cache, rate) = (SourceCache::default(), 48_000);
        let level = |v: &[f32]| 20.0 * (v.iter().map(|x| f64::from(x * x)).sum::<f64>() / v.len().max(1) as f64).sqrt().max(1e-9).log10();
        let mut known = std::collections::HashMap::new();
        for mut b in list() {
            for i in 0..b.pads.len() {
                let w = b.pads[i].clone();
                let Some(key) = w.source.song_key().filter(|_| is_beat(&w) && w.beat.is_none()) else { continue };
                let Some(mut info) = crate::song::parts::info(key).filter(Info::apart) else { continue };
                // Met de herkenning van nu, niet die van toen het liedje gesplitst werd.
                if !known.contains_key(key) {
                    let kit = crate::song::parts::load_many(key, &Part::KIT, 44_100).unwrap();
                    let kit: [Vec<f32>; 4] = std::array::from_fn(|k| kit[k].to_vec());
                    known.insert(key.to_string(), crate::analysis::stems::kit_hits(&kit, 44_100));
                }
                println!("{key}: {} klappen, eerst {}", known[key].len(), info.hits.len());
                info.hits = known[key].clone();
                let whole = render_pad(&w, &cache, rate).unwrap();
                let spots = b.pull_apart(i, Some(&info)).unwrap();
                let parts: Vec<_> = spots.iter().map(|p| b.pads[b.at(*p).unwrap()].clone()).collect();
                let sound: Vec<_> = parts.iter().map(|p| render_pad(p, &cache, rate).unwrap()).collect();
                assert!(sound.iter().all(|s| s.len() == whole.len()), "even lang, anders lopen ze uit elkaar");
                b.put_together(b.pads[i].set);
                let off: Vec<f32> = (0..whole.len()).map(|k| whole[k] - sound.iter().map(|s| s[k]).sum::<f32>()).collect();
                let g = Grid::of_song(w.source.song_key().unwrap()).unwrap();
                let bars = ((g.beat(w.end) - g.beat(w.start)) / 4.0).round() as usize;
                let beat = Beat::of(&info, (w.start, w.end), bars);
                let made = render_pad(&SamplePad { beat: Some(beat.clone()), ..w.clone() }, &cache, rate).unwrap();
                assert_eq!(made.len(), whole.len());
                let miss: Vec<f32> = whole.iter().zip(made.iter()).map(|(a, b)| a - b).collect();
                println!("{} | {bars} maat | hele beat {:.1} dB | delen {:?} | verschil {:.1} dB | zelfgemaakt verschil {:.1} dB", w.name, level(&whole), at(&spots), level(&off), level(&miss));
                for (k, l) in beat.lanes.iter().enumerate() {
                    let row: String = l.steps.iter().enumerate().map(|(s, x)| format!("{}{}", if s % 4 == 0 { " " } else { "" }, if x.on { "x" } else { "." })).collect();
                    println!("   {:?}{row}   nieuwe klap {:?}", KINDS[k], l.voice.map(|v| ((v.end - v.start) * 1000.0, v.late * 1000.0)));
                }
                // Zo te beluisteren: hele beat, delen samen, zelfgemaakt, elk twee keer.
                if let Ok(dir) = std::env::var("PADPLAY_WAV") {
                    let sum: Vec<f32> = whole.iter().zip(&off).map(|(a, b)| a - b).collect();
                    let all: Vec<f32> = [&whole[..], &whole, &sum, &sum, &made, &made].concat();
                    crate::song::parts::write_flac(&Path::new(&dir).join(format!("{}.flac", w.name)), rate, &all).unwrap();
                }
            }
        }
    }

    #[test]
    fn names_stay_short() {
        assert_eq!((tag("Beat 1"), tag("Hele beat"), tag("Mijn beat 2")), ("B1".into(), "Hele b".into(), "M2".into()));
    }
}
