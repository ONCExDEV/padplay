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

/// Twee drukken die dichter dan dit bij elkaar liggen tellen als één moment: op dezelfde pad
/// één druk, op verschillende pads een akkoord (samen gedrukt).
pub const MIN_GAP: f64 = 0.06;

/// Drukken die tijdens het opnemen dichter dan dit bij elkaar liggen, zijn samen gedrukt: een
/// mens drukt een akkoord nooit precies tegelijk in.
pub const CHORD_WINDOW: f64 = 0.08;

/// Een druk die zo kort na de vorige komt, was waarschijnlijk samen bedoeld (bij het nakijken).
pub const CLOSE: f64 = 0.13;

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

    /// Sorteren en binnen de opname houden. Drukken op hetzelfde moment worden een akkoord (met
    /// precies dezelfde tijd); dezelfde pad twee keer op één moment telt één keer.
    fn clean(&self, mut p: Vec<Press>) -> Vec<Press> {
        p.retain(|x| x.0.is_finite() && x.2.is_grid());
        for x in p.iter_mut() {
            x.0 = x.0.clamp(self.from, self.end);
        }
        p.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut out: Vec<Press> = Vec::with_capacity(p.len());
        let mut chord_at = f64::NEG_INFINITY;
        let mut chord_from = 0;
        for x in p {
            if x.0 - chord_at < MIN_GAP {
                if out[chord_from..].iter().any(|o| o.1 == x.1 && o.2 == x.2) {
                    continue;
                }
                out.push((chord_at, x.1, x.2));
            } else {
                chord_at = x.0;
                chord_from = out.len();
                out.push(x);
            }
        }
        out
    }

    /// De drukken van hetzelfde moment als druk `i` (het akkoord), als bereik in `presses`.
    pub fn chord(&self, i: usize) -> std::ops::Range<usize> {
        let Some(p) = self.presses.get(i) else { return i..i };
        let same = |q: &Press| (q.0 - p.0).abs() < 1e-9;
        let mut a = i;
        while a > 0 && same(&self.presses[a - 1]) {
            a -= 1;
        }
        let mut b = i + 1;
        while b < self.presses.len() && same(&self.presses[b]) {
            b += 1;
        }
        a..b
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
        let next = self.presses.get(self.chord(i).end).map(|n| n.0).unwrap_or(self.end);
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

    /// Druk `i` naar songtijd `t` verplaatsen (met de pads die tegelijk gedrukt zijn). Hij blijft
    /// tussen zijn buren (met een kleine marge) zodat de volgorde van de knippen niet ongemerkt
    /// verandert. Geeft de nieuwe tijd.
    pub fn move_to(&mut self, i: usize, t: f64) -> Option<f64> {
        let cur = self.presses.get(i)?.0;
        let chord = self.chord(i);
        let lo = if chord.start == 0 { self.from } else { self.presses[chord.start - 1].0 + MIN_GAP };
        let hi = self.presses.get(chord.end).map(|n| n.0 - MIN_GAP).unwrap_or(self.end);
        if hi < lo {
            return None;
        }
        let t = t.clamp(lo, hi);
        if (t - cur).abs() < 1e-6 {
            return None;
        }
        self.snapshot();
        for p in &mut self.presses[chord] {
            p.0 = t;
        }
        self.selected = Some(i);
        Some(t)
    }

    /// Een druk toevoegen (bijvoorbeeld een vergeten knip). Vlak bij een bestaand moment komt hij
    /// daar bij (samen gedrukt), tenzij die pad er al is. Geeft de index.
    pub fn insert(&mut self, t: f64, page: u8, pad: Pad) -> Option<usize> {
        if !pad.is_grid() || !t.is_finite() || t < self.from - 1e-9 || t > self.end + 1e-9 {
            return None;
        }
        let mut t = t;
        if let Some(i) = self.presses.iter().position(|p| (p.0 - t).abs() < MIN_GAP) {
            let chord = self.chord(i);
            if self.presses[chord.clone()].iter().any(|p| p.1 == page && p.2 == pad) {
                return None;
            }
            t = self.presses[i].0;
            self.snapshot();
            self.presses.insert(chord.end, (t, page, pad));
            self.selected = Some(chord.end);
            return Some(chord.end);
        }
        self.snapshot();
        let i = self.presses.partition_point(|p| p.0 < t);
        self.presses.insert(i, (t, page, pad));
        self.selected = Some(i);
        Some(i)
    }

    /// Druk `i` samen laten klinken met het moment ervoor (een akkoord): hij krijgt dezelfde tijd.
    /// Staat die pad daar al, dan blijft er één over.
    pub fn join_prev(&mut self, i: usize) -> bool {
        let chord = self.chord(i);
        if chord.start == 0 || i >= self.presses.len() {
            return false;
        }
        self.snapshot();
        self.join_to_prev(i..i + 1);
        true
    }

    fn join_to_prev(&mut self, which: std::ops::Range<usize>) {
        let prev = self.chord(which.start - 1);
        let t = self.presses[prev.start].0;
        let moved: Vec<Press> = self.presses[which.clone()].to_vec();
        for p in &mut self.presses[which] {
            p.0 = t;
        }
        let all = self.presses.clone();
        self.presses = self.clean(all);
        self.selected = moved.iter().find_map(|m| self.presses.iter().position(|q| q.0 == t && q.1 == m.1 && q.2 == m.2)).or(Some(prev.start.min(self.presses.len().saturating_sub(1))));
    }

    /// Druk `i` uit zijn akkoord halen: hij wordt een eigen druk, net na de andere pads.
    pub fn split(&mut self, i: usize) -> bool {
        let chord = self.chord(i);
        if chord.len() < 2 {
            return false;
        }
        let t = self.presses[i].0;
        let next = self.presses.get(chord.end).map(|n| n.0).unwrap_or(self.end);
        let room = next - t;
        if room < 2.5 * MIN_GAP {
            return false;
        }
        let nt = t + (room / 2.0).min(0.15);
        self.snapshot();
        let p = self.presses.remove(i);
        let pos = self.presses.partition_point(|q| q.0 <= nt);
        self.presses.insert(pos, (nt, p.1, p.2));
        self.selected = Some(pos);
        true
    }

    /// Kan druk `i` uit zijn akkoord gehaald worden (zit hij in een akkoord en is er ruimte)?
    pub fn can_split(&self, i: usize) -> bool {
        let chord = self.chord(i);
        let next = self.presses.get(chord.end).map(|n| n.0).unwrap_or(self.end);
        chord.len() > 1 && self.presses.get(i).is_some_and(|p| next - p.0 >= 2.5 * MIN_GAP)
    }

    /// Eerste druk van elk moment dat vlak na het vorige komt (binnen `CLOSE`): waarschijnlijk
    /// samen bedoeld.
    pub fn close_to_prev(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.presses.len() {
            let chord = self.chord(i);
            if chord.start > 0 && self.presses[chord.start].0 - self.presses[chord.start - 1].0 < CLOSE {
                out.push(chord.start);
            }
            i = chord.end;
        }
        out
    }

    /// Alle momenten vlak na het vorige samenvoegen. Geeft hoeveel.
    pub fn join_all_close(&mut self) -> usize {
        if self.close_to_prev().is_empty() {
            return 0;
        }
        self.snapshot();
        let mut n = 0;
        while let Some(&i) = self.close_to_prev().first() {
            let chord = self.chord(i);
            self.join_to_prev(chord);
            n += 1;
        }
        n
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
    /// Echte tijd van de vorige druk in deze opname (vóór het afronden op de maat).
    last_raw: Option<f64>,
}

impl Recording {
    pub fn new(from: f64, now: f64, count_in: f64) -> Self {
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: Vec::new(), end: None, punch: None, wait_pad: false, last_raw: None }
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
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: kept, end: None, punch: Some(take), wait_pad: false, last_raw: None }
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
        let mut tq = quantize_time(a, t, q).max(self.from);
        // Zelfde moment: pads die samen gedrukt worden, horen bij elkaar (zoveel als je wilt).
        // Ze krijgen dezelfde tijd; dezelfde pad nog een keer op dat moment telt niet dubbel.
        // Telt hoe dicht je ze echt na elkaar drukte, niet waar ze na het afronden uitkomen: rond
        // een tel zouden ze anders op twee verschillende tellen belanden.
        let raw = self.last_raw.replace(t);
        if let Some(last) = self.presses.last()
            && match raw {
                Some(r) => (t - r).abs() < CHORD_WINDOW,
                None => (tq - last.0).abs() < CHORD_WINDOW,
            }
        {
            // Verder inspelen vanaf het eind van een opname: de bewaarde laatste druk daar is
            // geen akkoord om aan te vullen.
            if self.punch.as_ref().is_some_and(|take| self.from >= take.end && last.0 >= take.end && take.presses.last() == Some(last)) {
                return;
            }
            tq = last.0;
            if self.presses.iter().rev().take_while(|p| (p.0 - tq).abs() < 1e-9).any(|p| p.1 == page && p.2 == pad) {
                return;
            }
        }
        self.presses.push((tq, page, pad));
    }

    /// Een pad bij het vorige moment zetten (samen gedrukt), bijvoorbeeld met Shift+klik op het
    /// scherm. Geeft false als er nog geen druk is of die pad er al bij staat.
    pub fn join_last(&mut self, page: u8, pad: Pad) -> bool {
        let Some(&(t, _, _)) = self.presses.last() else { return false };
        if self.end.is_some() || self.presses.iter().rev().take_while(|p| (p.0 - t).abs() < 1e-9).any(|p| p.1 == page && p.2 == pad) {
            return false;
        }
        self.presses.push((t, page, pad));
        true
    }

    /// Verkeerde pad gedrukt: de laatste druk weghalen. Geeft de songtijd terug waar het liedje
    /// opnieuw moet beginnen: `lead` seconden vóór die druk, maar nooit vóór de druk daarvoor
    /// (die blijft staan) of vóór het begin van de opname.
    pub fn undo_last(&mut self, lead: f64) -> Option<(f64, (f64, u8, Pad))> {
        let last = self.presses.pop()?;
        self.last_raw = None;
        // Een pad die op hetzelfde moment gedrukt was, blijft staan maar is geen ondergrens.
        let floor = self.presses.iter().rev().find(|p| p.0 < last.0 - 1e-9).map(|p| p.0 + 0.05).unwrap_or(self.from).max(self.from);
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
        r.press(&a, 2.01, 0, Pad::grid(1, 0), RecQuantize::Beat);
        assert_eq!(r.presses.len(), 2, "zelfde tel: samen gedrukt, dezelfde pad telt één keer");
        assert_eq!(r.presses[0].0, r.presses[1].0);
    }

    #[test]
    fn many_pads_can_be_recorded_at_once() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let mut r = Recording::new(1.0, 0.0, 0.0);
        r.started = true;
        // Vijf pads binnen een paar honderdsten: allemaal samen, zelfde tijd.
        for (k, x) in [0u8, 1, 2, 3, 4].into_iter().enumerate() {
            r.press(&a, 2.0 + k as f64 * 0.015, 0, Pad::grid(x, 0), RecQuantize::Off);
        }
        assert_eq!(r.presses.len(), 5);
        assert!(r.presses.iter().all(|p| p.0 == 2.0));
        // Shift+klik: bij het vorige moment.
        assert!(r.join_last(1, Pad::grid(7, 7)));
        assert!(!r.join_last(1, Pad::grid(7, 7)), "dezelfde pad niet twee keer");
        r.press(&a, 3.0, 0, Pad::grid(6, 6), RecQuantize::Off);
        let mut take = r.finish(4.0);
        assert_eq!(take.presses.len(), 7, "nakijken houdt alle pads van het akkoord");
        assert_eq!(take.chord(2), 0..6);
        assert_eq!(take.segment(3), Some((2.0, 3.0)), "het akkoord klinkt tot de volgende druk");
        // Verschuiven neemt het hele akkoord mee.
        assert_eq!(take.move_to(1, 2.2), Some(2.2));
        assert!(take.presses[..6].iter().all(|p| p.0 == 2.2));
        // Een pad toevoegen vlak bij het akkoord: hij komt erbij.
        let i = take.insert(2.23, 0, Pad::grid(5, 5)).unwrap();
        assert_eq!(take.presses[i].0, 2.2);
        assert_eq!(take.chord(0).len(), 7);
        assert!(take.insert(2.21, 0, Pad::grid(5, 5)).is_none());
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
        // Gesorteerd, niet vóór het begin, niet-rasterpads weg; samen gedrukt = zelfde tijd.
        assert_eq!(t.presses.len(), 4);
        assert_eq!(t.presses[0], (1.0, 0, Pad::grid(5, 5)));
        assert_eq!(t.presses[1].2, Pad::grid(0, 0));
        assert_eq!(t.presses[2], (2.0, 0, Pad::grid(4, 4)));
        assert_eq!(t.segment(1), Some((2.0, 5.0)));
        assert_eq!(t.segment(3), Some((5.0, 10.0)));
        assert_eq!(t.at_time(4.9), Some(2));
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
    fn presses_can_be_joined_and_split_while_reviewing() {
        let (p, q, r) = (Pad::grid(0, 0), Pad::grid(1, 0), Pad::grid(2, 0));
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, p), (1.1, 0, q), (2.0, 0, r), (3.0, 0, p)]);
        assert_eq!(t.close_to_prev(), vec![1], "0,1 s na de vorige: waarschijnlijk samen");
        // Samen met de vorige: één moment, één stukje.
        assert!(t.join_prev(1));
        assert_eq!(t.chord(0), 0..2);
        assert_eq!((t.presses[1].0, t.selected), (1.0, Some(1)));
        assert!(t.close_to_prev().is_empty());
        // Weer los: een eigen druk net erna, de rest blijft staan.
        assert!(t.can_split(1));
        assert!(t.split(1));
        assert_eq!(t.chord(0), 0..1);
        assert!(t.presses[1].0 > 1.0 + MIN_GAP && t.presses[1].0 < 2.0 - MIN_GAP && t.presses[1].2 == q);
        assert_eq!(t.presses.len(), 4);
        // Een losse druk kun je niet losmaken; de eerste niet met een vorige samenvoegen.
        assert!(!t.split(3) && !t.join_prev(0));
        // Ongedaan maken.
        assert!(t.undo());
        assert_eq!(t.chord(0), 0..2);
        // Dezelfde pad bij het vorige moment telt één keer.
        let mut d = Take::new(0.0, 10.0, &[(1.0, 0, p), (1.05 + MIN_GAP, 0, p)]);
        assert!(d.join_prev(1));
        assert_eq!(d.presses.len(), 1);
        // Alles wat vlak na elkaar kwam in één keer.
        let mut a = Take::new(0.0, 10.0, &[(1.0, 0, p), (1.1, 0, q), (2.0, 0, r), (2.08, 0, p), (4.0, 0, q)]);
        assert_eq!(a.join_all_close(), 2);
        assert_eq!((a.chord(0), a.chord(2), a.presses.len()), (0..2, 2..4, 5));
    }

    #[test]
    fn pads_pressed_together_around_a_beat_stay_together() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let beat = a.beats[4];
        let mut rec = Recording::new(0.0, 0.0, 0.0);
        rec.started = true;
        // Net voor en net na de tel: afgerond zouden ze op twee halve tellen vallen.
        let (p, q) = (Pad::grid(0, 0), Pad::grid(1, 0));
        let half = (a.beats[5] - beat) / 2.0;
        let at = beat + half / 2.0;
        rec.press(&a, at - 0.03, 0, p, RecQuantize::Half);
        rec.press(&a, at + 0.03, 0, q, RecQuantize::Half);
        assert_eq!(rec.presses.len(), 2);
        assert_eq!(rec.presses[0].0, rec.presses[1].0, "samen gedrukt = hetzelfde moment");
        // Een echte tweede druk later is wel een nieuw moment.
        rec.press(&a, at + 0.3, 0, p, RecQuantize::Half);
        assert!(rec.presses[2].0 > rec.presses[0].0);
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
