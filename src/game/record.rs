//! Opnemen in de Studio: het liedje speelt door en elke druk op een pad wordt een knipmoment.

use crate::analysis::Analysis;
use crate::device::Pad;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RecQuantize {
    Off,
    #[default]
    Half,
    Beat,
}

impl RecQuantize {
    pub const ALL: [RecQuantize; 3] = [RecQuantize::Off, RecQuantize::Half, RecQuantize::Beat];

    pub fn name(self) -> &'static str {
        match self {
            RecQuantize::Off => "Uit",
            RecQuantize::Half => "½ tel",
            RecQuantize::Beat => "Tel",
        }
    }
}

/// Leg een tijd op het dichtstbijzijnde (halve) tel-raster van het liedje.
pub fn quantize_time(a: &Analysis, t: f64, q: RecQuantize) -> f64 {
    if q == RecQuantize::Off || a.beats.is_empty() {
        return t;
    }
    let b = a.beat_at(t);
    let mut grid: Vec<f64> = Vec::with_capacity(6);
    for k in b.saturating_sub(1)..(b + 2).min(a.beats.len()) {
        let bt = a.beats[k];
        grid.push(bt);
        if q == RecQuantize::Half {
            let next = a.beats.get(k + 1).copied().unwrap_or(bt + a.beat_period());
            grid.push((bt + next) / 2.0);
        }
    }
    grid.into_iter().min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())).unwrap_or(t)
}

/// Eén opgenomen druk: (songtijd, pagina, pad).
pub type Press = (f64, u8, Pad);

/// Twee drukken die dichter dan dit bij elkaar liggen tellen als één.
pub const MIN_GAP: f64 = 0.06;

/// Stap voor fijn verschuiven zonder raster.
pub const FINE_STEP: f64 = 0.02;

/// Volgend (of vorig) rasterpunt na `t`: tellen, of tellen en halve tellen. Zonder raster een
/// kleine vaste stap.
pub fn grid_step(a: &Analysis, t: f64, q: RecQuantize, forward: bool) -> f64 {
    let fine = if forward { t + FINE_STEP } else { t - FINE_STEP };
    if q == RecQuantize::Off || a.beats.is_empty() {
        return fine;
    }
    let period = a.beat_period().max(1e-3);
    let b = a.beat_at(t);
    let mut grid: Vec<f64> = Vec::with_capacity(12);
    let first = b.saturating_sub(2);
    for k in first..b + 3 {
        let bt = a.beats.get(k).copied().unwrap_or_else(|| a.beats[a.beats.len() - 1] + (k + 1 - a.beats.len()) as f64 * period);
        let next = a.beats.get(k + 1).copied().unwrap_or(bt + period);
        grid.push(bt);
        if q == RecQuantize::Half {
            grid.push((bt + next) / 2.0);
        }
    }
    let eps = 0.005;
    let pick = if forward { grid.into_iter().filter(|g| *g > t + eps).min_by(|x, y| x.total_cmp(y)) } else { grid.into_iter().filter(|g| *g < t - eps).max_by(|x, y| x.total_cmp(y)) };
    pick.unwrap_or(if forward { t + period } else { t - period })
}

/// Een afgeronde opname die je nog kunt nakijken en verbeteren voordat hij in de indeling komt.
/// Elke wijziging kan ongedaan worden gemaakt.
#[derive(Clone, Debug, Default)]
pub struct Take {
    /// Songtijd waar de opname begon (geen druk ervoor).
    pub from: f64,
    /// Songtijd waar de opname eindigt.
    pub end: f64,
    /// Altijd op tijd gesorteerd.
    pub presses: Vec<Press>,
    /// Gekozen druk (index in `presses`).
    pub selected: Option<usize>,
    undo: Vec<(Vec<Press>, f64, Option<usize>)>,
    redo: Vec<(Vec<Press>, f64, Option<usize>)>,
}

/// Opnameconcept op schijf. De tijdelijke selectie en wijzigingsgeschiedenis horen bij de sessie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub from: f64,
    pub end: f64,
    pub presses: Vec<Press>,
    pub blank: bool,
}

impl Draft {
    pub fn from_take(take: &Take, blank: bool) -> Self {
        Self { from: take.from, end: take.end, presses: take.presses.clone(), blank }
    }

    pub fn matches(&self, take: &Take, blank: bool) -> bool {
        self.from == take.from && self.end == take.end && self.blank == blank && self.presses == take.presses
    }

    pub fn into_take(self, duration: f64) -> Option<Take> {
        if !self.from.is_finite() || !self.end.is_finite() || self.from < 0.0 || self.end < self.from || self.from >= duration {
            return None;
        }
        let end = self.end.min(duration);
        let presses: Vec<_> = self.presses.into_iter().filter(|p| p.0 >= self.from && p.0 <= end && p.1 < crate::song::map::MAX_PAGES).collect();
        Some(Take::new(self.from, end, &presses))
    }
}

const TAKE_HISTORY: usize = 200;

impl Take {
    pub fn new(from: f64, end: f64, presses: &[Press]) -> Self {
        let mut t = Take { from, end: end.max(from), presses: Vec::new(), selected: None, undo: Vec::new(), redo: Vec::new() };
        t.presses = t.clean(presses.to_vec());
        t
    }

    /// Sorteren, binnen de opname houden en dubbele drukken (vlak na elkaar) samenvoegen.
    fn clean(&self, mut p: Vec<Press>) -> Vec<Press> {
        p.retain(|x| x.0.is_finite() && x.2.is_grid());
        for x in p.iter_mut() {
            x.0 = x.0.clamp(self.from, self.end);
        }
        p.sort_by(|x, y| x.0.total_cmp(&y.0));
        p.dedup_by(|b, a| b.0 - a.0 < MIN_GAP);
        p
    }

    fn snapshot(&mut self) {
        self.undo.push((self.presses.clone(), self.end, self.selected));
        if self.undo.len() > TAKE_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some((p, e, s)) = self.undo.pop() else { return false };
        self.redo.push((std::mem::replace(&mut self.presses, p), self.end, self.selected));
        self.end = e;
        self.selected = s.filter(|i| *i < self.presses.len());
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((p, e, s)) = self.redo.pop() else { return false };
        self.undo.push((std::mem::replace(&mut self.presses, p), self.end, self.selected));
        self.end = e;
        self.selected = s.filter(|i| *i < self.presses.len());
        true
    }

    /// Waar het stukje van druk `i` klinkt: van de druk tot de volgende (of het einde).
    pub fn segment(&self, i: usize) -> Option<(f64, f64)> {
        let p = self.presses.get(i)?;
        let next = self.presses.get(i + 1).map(|n| n.0).unwrap_or(self.end);
        Some((p.0, next.max(p.0)))
    }

    /// Druk die op songtijd `t` klinkt (de laatste druk op of vóór `t`).
    pub fn at_time(&self, t: f64) -> Option<usize> {
        self.presses.iter().rposition(|p| p.0 <= t + 1e-9)
    }

    /// Eerste druk na `after` (of de eerste) op deze pad.
    pub fn next_on_pad(&self, page: u8, pad: Pad, after: Option<usize>) -> Option<usize> {
        let n = self.presses.len();
        let start = after.map(|i| i + 1).unwrap_or(0);
        (0..n).map(|k| (start + k) % n).find(|&i| self.presses[i].1 == page && self.presses[i].2 == pad)
    }

    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.presses.len() {
            return false;
        }
        self.snapshot();
        self.presses.remove(i);
        self.selected = if self.presses.is_empty() { None } else { Some(i.min(self.presses.len() - 1)) };
        true
    }

    /// Een andere pad (en pagina) voor druk `i`: zelfde moment, ander stukje knop.
    pub fn set_pad(&mut self, i: usize, page: u8, pad: Pad) -> bool {
        if !pad.is_grid() {
            return false;
        }
        let Some(p) = self.presses.get(i) else { return false };
        if p.1 == page && p.2 == pad {
            return false;
        }
        self.snapshot();
        self.presses[i].1 = page;
        self.presses[i].2 = pad;
        self.selected = Some(i);
        true
    }

    /// Druk `i` naar songtijd `t` verplaatsen. Hij blijft tussen zijn buren (met een kleine
    /// marge) zodat de volgorde van de knippen niet ongemerkt verandert. Geeft de nieuwe tijd.
    pub fn move_to(&mut self, i: usize, t: f64) -> Option<f64> {
        let cur = self.presses.get(i)?.0;
        let lo = if i == 0 { self.from } else { self.presses[i - 1].0 + MIN_GAP };
        let hi = self.presses.get(i + 1).map(|n| n.0 - MIN_GAP).unwrap_or(self.end);
        if hi < lo {
            return None;
        }
        let t = t.clamp(lo, hi);
        if (t - cur).abs() < 1e-6 {
            return None;
        }
        self.snapshot();
        self.presses[i].0 = t;
        self.selected = Some(i);
        Some(t)
    }

    /// Een druk toevoegen (bijvoorbeeld een vergeten knip). Geeft de index.
    pub fn insert(&mut self, t: f64, page: u8, pad: Pad) -> Option<usize> {
        if !pad.is_grid() || !t.is_finite() || t < self.from - 1e-9 || t > self.end + 1e-9 {
            return None;
        }
        if self.presses.iter().any(|p| (p.0 - t).abs() < MIN_GAP) {
            return None;
        }
        self.snapshot();
        let i = self.presses.partition_point(|p| p.0 < t);
        self.presses.insert(i, (t, page, pad));
        self.selected = Some(i);
        Some(i)
    }

    /// Waar het liedje begint als je vanaf druk `i` opnieuw opneemt: `lead` seconden ervoor,
    /// maar nooit vóór de druk daarvoor (die blijft staan) of vóór het begin.
    pub fn punch_start(&self, i: usize, lead: f64) -> f64 {
        let Some(p) = self.presses.get(i) else { return self.end };
        let floor = if i == 0 { self.from } else { self.presses[i - 1].0 + 0.05 };
        (p.0 - lead).max(floor).max(self.from).min(p.0)
    }

    /// De drukken vóór `t`: die blijven staan als je vanaf `t` opnieuw opneemt.
    pub fn kept_before(&self, t: f64) -> Vec<Press> {
        self.presses.iter().copied().filter(|p| p.0 < t - 1e-9).collect()
    }

    /// Opnieuw ingespeeld van `from` tot `stop`: alles daartussen wordt vervangen door
    /// `recorded`, wat erna kwam blijft staan. `recorded` mag de bewaarde drukken vóór `from`
    /// bevatten (zoals de opname ze toont); ook die volgen de nieuwe opname.
    pub fn punch(&mut self, from: f64, recorded: &[Press], stop: f64) {
        self.snapshot();
        let stop = stop.max(from);
        // Vóór de inval telt wat de opname nog heeft: met "vorige druk weg" kun je daar ook in.
        let mut all: Vec<Press> = recorded.iter().copied().filter(|p| p.0 < stop + 1e-9).collect();
        all.extend(self.presses.iter().copied().filter(|p| p.0 > stop + MIN_GAP));
        self.end = self.end.max(stop);
        self.presses = self.clean(all);
        self.selected = self.presses.iter().position(|p| p.0 >= from - 1e-9).or(self.presses.len().checked_sub(1));
    }
}

/// Lopende opname.
#[derive(Clone, Debug, Default)]
pub struct Recording {
    /// Songtijd waar de opname begon.
    pub from: f64,
    /// Klok-tijd waarop het liedje begint te spelen (na het aftellen).
    pub play_at: f64,
    pub started: bool,
    /// (songtijd, pagina, pad)
    pub presses: Vec<(f64, u8, Pad)>,
    /// Songtijd waar gestopt is.
    pub end: Option<f64>,
    /// Opnieuw inspelen in een bestaande opname: die opname (de rest erna blijft staan).
    pub punch: Option<Take>,
    /// Wacht op de eerste druk op een pad: dan pas begint het liedje (op `from`).
    pub wait_pad: bool,
}

impl Recording {
    pub fn new(from: f64, now: f64, count_in: f64) -> Self {
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: Vec::new(), end: None, punch: None, wait_pad: false }
    }

    /// Een opname die pas begint bij de eerste druk op een pad.
    pub fn on_first_pad(from: f64) -> Self {
        Self { wait_pad: true, ..Self::new(from, f64::INFINITY, 0.0) }
    }

    /// De eerste druk: het liedje begint nu, op `from`. Geeft true als het hiermee begon.
    pub fn start_at_pad(&mut self, now: f64) -> bool {
        if !self.wait_pad || self.started {
            return false;
        }
        self.wait_pad = false;
        self.play_at = now;
        self.started = true;
        true
    }

    /// Opnieuw inspelen vanaf `from` in een opname die je aan het nakijken bent. De drukken
    /// ervoor blijven staan en zijn meteen zichtbaar.
    pub fn punch_in(take: Take, from: f64, now: f64, count_in: f64) -> Self {
        let kept = if from >= take.end { take.presses.clone() } else { take.kept_before(from) };
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: kept, end: None, punch: Some(take), wait_pad: false }
    }

    /// Opname klaar: een opname om na te kijken. `stop` = songtijd waar gestopt is.
    pub fn finish(self, stop: f64) -> Take {
        match self.punch {
            Some(mut take) => {
                take.punch(self.from, &self.presses, stop);
                take
            }
            None => {
                let mut t = Take::new(self.from, stop, &self.presses);
                t.selected = None;
                t
            }
        }
    }

    pub fn press(&mut self, a: &Analysis, t: f64, page: u8, pad: Pad, q: RecQuantize) {
        if self.end.is_some() || t < self.from - 0.05 {
            return;
        }
        let tq = quantize_time(a, t, q).max(self.from);
        // Zelfde moment (na kwantiseren): de laatste druk wint.
        if let Some(last) = self.presses.last_mut()
            && (last.0 - tq).abs() < 0.03
        {
            if self.punch.as_ref().is_none_or(|take| self.from < take.end || last.0 < take.end || !take.presses.last().is_some_and(|p| p == last)) {
                *last = (tq, page, pad);
            }
            return;
        }
        self.presses.push((tq, page, pad));
    }

    /// Verkeerde pad gedrukt: de laatste druk weghalen. Geeft de songtijd terug waar het liedje
    /// opnieuw moet beginnen: `lead` seconden vóór die druk, maar nooit vóór de druk daarvoor
    /// (die blijft staan) of vóór het begin van de opname.
    pub fn undo_last(&mut self, lead: f64) -> Option<(f64, (f64, u8, Pad))> {
        let last = self.presses.pop()?;
        let floor = self.presses.last().map(|p| p.0 + 0.05).unwrap_or(self.from).max(self.from);
        Some(((last.0 - lead).max(floor).min(last.0), last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizes_to_beats() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        // 120 BPM: tellen om de 0,5 s.
        let t = 2.13;
        assert!((quantize_time(&a, t, RecQuantize::Beat) - 2.0).abs() < 0.04);
        assert!((quantize_time(&a, 2.2, RecQuantize::Half) - 2.25).abs() < 0.04);
        assert_eq!(quantize_time(&a, t, RecQuantize::Off), t);
        let mut r = Recording::new(1.0, 0.0, 0.0);
        r.press(&a, 2.02, 0, Pad::grid(0, 0), RecQuantize::Beat);
        r.press(&a, 1.99, 0, Pad::grid(1, 0), RecQuantize::Beat);
        assert_eq!(r.presses.len(), 1, "zelfde tel: laatste druk wint");
        assert_eq!(r.presses[0].2, Pad::grid(1, 0));
    }

    #[test]
    fn undo_last_removes_the_wrong_press_and_rewinds_a_little() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let mut r = Recording::new(1.0, 0.0, 0.0);
        r.press(&a, 2.0, 0, Pad::grid(0, 0), RecQuantize::Off);
        r.press(&a, 5.0, 0, Pad::grid(1, 0), RecQuantize::Off);
        r.press(&a, 5.6, 0, Pad::grid(7, 7), RecQuantize::Off);
        // De verkeerde (laatste) druk gaat weg; terug tot 1 s ervoor, maar niet vóór de druk op 5,0.
        let (t, gone) = r.undo_last(1.0).unwrap();
        assert_eq!(gone.2, Pad::grid(7, 7));
        assert!((t - 5.05).abs() < 1e-9, "{t}");
        assert_eq!(r.presses.len(), 2);
        // Nog een keer: ruim terug, want daarvoor ligt de druk op 2,0 ver weg.
        let (t, _) = r.undo_last(1.0).unwrap();
        assert!((t - 4.0).abs() < 1e-9, "{t}");
        // Eerste druk: nooit vóór het begin van de opname.
        let (t, _) = r.undo_last(5.0).unwrap();
        assert!((t - 1.0).abs() < 1e-9, "{t}");
        assert!(r.undo_last(1.0).is_none());
    }

    fn take() -> Take {
        Take::new(1.0, 20.0, &[(2.0, 0, Pad::grid(0, 0)), (5.0, 0, Pad::grid(1, 0)), (8.0, 1, Pad::grid(2, 0)), (12.0, 0, Pad::grid(3, 0))])
    }

    #[test]
    fn take_cleans_and_finds_segments() {
        let t = Take::new(1.0, 10.0, &[(5.0, 0, Pad::grid(1, 0)), (2.0, 0, Pad::grid(0, 0)), (2.03, 0, Pad::grid(4, 4)), (0.2, 0, Pad::grid(5, 5)), (3.0, 0, Pad::top(0))]);
        // Gesorteerd, niet vóór het begin, dubbele en niet-rasterpads weg.
        assert_eq!(t.presses.len(), 3);
        assert_eq!(t.presses[0], (1.0, 0, Pad::grid(5, 5)));
        assert_eq!(t.presses[1].2, Pad::grid(0, 0));
        assert_eq!(t.segment(1), Some((2.0, 5.0)));
        assert_eq!(t.segment(2), Some((5.0, 10.0)));
        assert_eq!(t.at_time(4.9), Some(1));
        assert_eq!(t.at_time(0.5), None);
    }

    #[test]
    fn take_edits_can_be_undone_and_redone() {
        let mut t = take();
        assert!(!t.can_undo());
        assert!(t.set_pad(1, 2, Pad::grid(7, 7)));
        assert_eq!(t.presses[1], (5.0, 2, Pad::grid(7, 7)));
        assert!(t.remove(0));
        assert_eq!(t.presses.len(), 3);
        assert_eq!(t.selected, Some(0));
        assert!(t.undo());
        assert_eq!(t.presses.len(), 4);
        assert!(t.undo());
        assert_eq!(t.presses[1], (5.0, 0, Pad::grid(1, 0)));
        assert!(!t.undo());
        assert!(t.redo());
        assert_eq!(t.presses[1].2, Pad::grid(7, 7));
        // Een nieuwe wijziging wist wat je opnieuw had kunnen doen.
        assert!(t.remove(3));
        assert!(!t.can_redo());
    }

    #[test]
    fn moving_keeps_the_order_of_cuts() {
        let mut t = take();
        assert_eq!(t.move_to(1, 6.0), Some(6.0));
        // Niet voorbij de buren.
        assert_eq!(t.move_to(1, 100.0), Some(8.0 - MIN_GAP));
        assert_eq!(t.move_to(0, -5.0), Some(1.0));
        assert!(t.presses.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(t.move_to(0, 1.0), None, "niets veranderd = geen stap in de geschiedenis");
        assert_eq!(t.insert(3.0, 0, Pad::grid(6, 6)), Some(1));
        assert_eq!(t.insert(3.01, 0, Pad::grid(6, 6)), None, "te dicht op een andere druk");
        assert_eq!(t.insert(30.0, 0, Pad::grid(6, 6)), None, "buiten de opname");
    }

    #[test]
    fn grid_steps_follow_beats() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        // 120 BPM: tellen om de 0,5 s.
        assert!((grid_step(&a, 2.0, RecQuantize::Beat, true) - 2.5).abs() < 0.04);
        assert!((grid_step(&a, 2.0, RecQuantize::Half, true) - 2.25).abs() < 0.04);
        assert!((grid_step(&a, 2.1, RecQuantize::Beat, false) - 2.0).abs() < 0.04);
        assert!((grid_step(&a, 2.0, RecQuantize::Off, true) - (2.0 + FINE_STEP)).abs() < 1e-9);
    }

    #[test]
    fn punching_in_replaces_only_the_part_you_play_again() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let t = take();
        // Opnieuw vanaf de druk op 8,0, met 1 s aanloop: niet vóór de druk op 5,0.
        let from = t.punch_start(2, 1.0);
        assert!((from - 7.0).abs() < 1e-9);
        let mut r = Recording::punch_in(t, from, 0.0, 0.0);
        assert_eq!(r.presses.len(), 2, "drukken ervoor blijven zichtbaar");
        r.started = true;
        r.press(&a, 7.5, 0, Pad::grid(6, 0), RecQuantize::Off);
        r.press(&a, 9.0, 0, Pad::grid(6, 1), RecQuantize::Off);
        // Gestopt op 10: de oude druk op 8,0 is vervangen, die op 12,0 blijft.
        let take = r.finish(10.0);
        let pads: Vec<Pad> = take.presses.iter().map(|p| p.2).collect();
        assert_eq!(pads, vec![Pad::grid(0, 0), Pad::grid(1, 0), Pad::grid(6, 0), Pad::grid(6, 1), Pad::grid(3, 0)]);
        assert_eq!(take.end, 20.0);
        assert_eq!(take.selected, Some(2));
        // En dat is in één keer ongedaan te maken.
        let mut take = take;
        assert!(take.undo());
        assert_eq!(take.presses.len(), 4);
        assert_eq!(take.presses[2].2, Pad::grid(2, 0));
    }

    #[test]
    fn start_on_first_pad_waits_and_begins_with_that_press() {
        let mut r = Recording::on_first_pad(12.0);
        assert!(r.wait_pad && !r.started);
        assert!(r.start_at_pad(100.0), "eerste druk start het liedje");
        assert!(r.started && !r.wait_pad);
        assert_eq!(r.from + (100.0 - r.play_at), 12.0, "die druk valt op het begin");
        assert!(!r.start_at_pad(101.0), "maar één keer");
        let mut normal = Recording::new(0.0, 5.0, 2.0);
        assert!(!normal.start_at_pad(6.0), "gewone opname telt af");
    }

    #[test]
    fn a_fresh_recording_becomes_a_take() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let mut r = Recording::new(1.0, 0.0, 0.0);
        r.started = true;
        r.press(&a, 2.0, 0, Pad::grid(0, 0), RecQuantize::Off);
        r.press(&a, 3.0, 0, Pad::grid(1, 0), RecQuantize::Off);
        let t = r.finish(6.0);
        assert_eq!((t.from, t.end, t.presses.len()), (1.0, 6.0, 2));
        assert!(!t.can_undo());
        assert_eq!(t.next_on_pad(0, Pad::grid(1, 0), None), Some(1));
        assert_eq!(t.next_on_pad(0, Pad::grid(1, 0), Some(1)), Some(1), "rondgaand zoeken");
        assert_eq!(t.next_on_pad(1, Pad::grid(1, 0), None), None);
    }

    #[test]
    fn saved_draft_resumes_from_its_stop_and_keeps_existing_presses() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let early = (1.0, 0, Pad::grid(0, 0));
        let at_stop = (2.5, 1, Pad::grid(1, 0));
        let take = Take::new(0.0, 2.5, &[early, at_stop]);
        let draft: Draft = serde_json::from_slice(&serde_json::to_vec(&Draft::from_take(&take, true)).unwrap()).unwrap();
        assert!(draft.matches(&take, true));
        let stop = draft.end;
        let mut r = Recording::punch_in(draft.into_take(8.0).unwrap(), stop, 10.0, 2.0);
        assert_eq!((r.from, r.play_at), (2.5, 12.0));
        r.press(&a, 2.5, 1, Pad::grid(2, 0), RecQuantize::Off);
        let new = (3.2, 2, Pad::grid(3, 0));
        r.press(&a, new.0, new.1, new.2, RecQuantize::Off);
        let resumed = r.finish(4.0);
        assert_eq!(resumed.presses, [early, at_stop, new]);
        assert_eq!(resumed.end, 4.0);
    }
}
