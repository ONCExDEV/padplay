//! Opnemen in de Studio: het liedje speelt door en elke druk op een pad wordt een knipmoment.

use crate::analysis::Analysis;
use crate::analysis::stems::DrumKind;
use crate::device::Pad;
use crate::song::SongMap;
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
            RecQuantize::Off => t!("20 ms", "20 ms"),
            RecQuantize::Half => t!("Halve tel", "Half beat"),
            RecQuantize::Beat => t!("Hele tel", "Beat"),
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

/// Eén opgenomen druk: (songtijd, pagina, pad, met welke hand).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Press(pub f64, pub u8, pub Pad, #[serde(default)] pub Hand);

/// Bij welke laag een druk hoort: de eerste opname is laag 0, elke hand die je er later overheen
/// speelt is er een meer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hand {
    pub nr: u8,
    /// Wanneer er echt gedrukt is. Zolang dit bekend is, bepaalt de app of de druk bij een moment
    /// van de andere hand hoort; zelf verplaatst, samengevoegd of losgemaakt = None.
    pub raw: Option<f64>,
    /// Waar de druk komt als hij los blijft (op de maat gelegd als dat aan staat).
    pub grid: f64,
}

impl Press {
    pub fn plain(&self) -> (f64, u8, Pad) {
        (self.0, self.1, self.2)
    }
}

/// Een slag op een van je drums, precies wanneer je hem speelde. Pad en soort in plaats van een nummer, zodat
/// hij klopt als je intussen iets aan je drums verandert.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub t: f64,
    pub pad: Pad,
    pub kind: DrumKind,
    pub strength: f32,
}

impl From<(f64, u8, Pad)> for Press {
    fn from(p: (f64, u8, Pad)) -> Self {
        Press(p.0, p.1, p.2, Hand::default())
    }
}

impl PartialEq<(f64, u8, Pad)> for Press {
    fn eq(&self, o: &(f64, u8, Pad)) -> bool {
        self.plain() == *o
    }
}

/// Twee drukken die dichter dan dit bij elkaar liggen tellen als één moment: op dezelfde pad
/// één druk, op verschillende pads een akkoord (samen gedrukt).
pub const MIN_GAP: f64 = 0.06;

/// Drukken die tijdens het opnemen dichter dan dit bij elkaar liggen, zijn samen gedrukt: een
/// mens drukt een akkoord nooit precies tegelijk in.
pub const CHORD_WINDOW: f64 = 0.08;

/// Een druk die zo kort na de vorige komt, was waarschijnlijk samen bedoeld (bij het nakijken).
pub const CLOSE: f64 = 0.13;

/// Zoveel mogen twee handen verschillen om als samen te tellen: kleinste, grootste en gewone waarde.
pub const TOGETHER_MIN: f64 = 0.05;
pub const TOGETHER_MAX: f64 = 0.30;
pub const TOGETHER: f64 = 0.15;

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
    /// Begin van stukjes die op geen pad staan (uit een bestaande cover): die blijven zo.
    pub rests: Vec<f64>,
    /// Zoveel mogen de handen verschillen om als samen te tellen.
    pub window: f64,
    /// Wat samen gedrukt is, klinkt straks alleen als je alle pads samen drukt.
    pub only_together: bool,
    /// Gemaakt van een bestaande cover: de vingerafdruk daarvan.
    pub cover: Option<u64>,
    /// Wat je op je drums speelde, en in welk stuk van het liedje dat was.
    pub drums: Vec<Stroke>,
    pub drum_span: Option<(f64, f64)>,
    /// Alles gelijk met het liedje; uit = precies zoals je speelde.
    pub even: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// Eén stap in de geschiedenis van een opname.
#[derive(Clone, Debug)]
struct Step {
    presses: Vec<Press>,
    end: f64,
    selected: Option<usize>,
    window: f64,
    drums: Vec<Stroke>,
    drum_span: Option<(f64, f64)>,
    even: bool,
}

/// Opnameconcept op schijf. De tijdelijke selectie en wijzigingsgeschiedenis horen bij de sessie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub from: f64,
    pub end: f64,
    pub presses: Vec<Press>,
    pub blank: bool,
    #[serde(default)]
    pub rests: Vec<f64>,
    #[serde(default = "default_window")]
    pub window: f64,
    #[serde(default = "default_true")]
    pub only_together: bool,
    #[serde(default)]
    pub cover: Option<u64>,
    #[serde(default)]
    pub drums: Vec<Stroke>,
    #[serde(default)]
    pub drum_span: Option<(f64, f64)>,
    /// None = een concept van voor deze keuze: de drukken staan zoals ze toen bewaard zijn.
    #[serde(default)]
    pub even: Option<bool>,
}

fn default_window() -> f64 {
    TOGETHER
}

fn default_true() -> bool {
    true
}

impl Draft {
    pub fn from_take(take: &Take, blank: bool) -> Self {
        Self {
            from: take.from,
            end: take.end,
            presses: take.presses.clone(),
            blank,
            rests: take.rests.clone(),
            window: take.window,
            only_together: take.only_together,
            cover: take.cover,
            drums: take.drums.clone(),
            drum_span: take.drum_span,
            even: Some(take.even),
        }
    }

    pub fn matches(&self, take: &Take, blank: bool) -> bool {
        self.from == take.from
            && self.end == take.end
            && self.blank == blank
            && self.window == take.window
            && self.only_together == take.only_together
            && self.cover == take.cover
            && self.presses == take.presses
            && self.drums == take.drums
            && self.drum_span == take.drum_span
            && self.even == Some(take.even)
    }

    pub fn into_take(self, duration: f64) -> Option<Take> {
        if !self.from.is_finite() || !self.end.is_finite() || self.from < 0.0 || self.end < self.from || self.from >= duration {
            return None;
        }
        let end = self.end.min(duration);
        let presses: Vec<_> = self.presses.into_iter().filter(|p| p.0 >= self.from && p.0 <= end && p.1 < crate::song::map::MAX_PAGES).collect();
        let mut take = Take::new(self.from, end, &presses);
        if self.even.is_none() && self.cover.is_none() {
            // Een ouder concept onthield alleen waar een druk staat. Dat is dan wat je speelde, zodat ook
            // die opname gelijk gezet kan worden met het liedje.
            for p in take.presses.iter_mut().filter(|p| p.3.nr == 0 && p.3.raw.is_none()) {
                (p.3.raw, p.3.grid) = (Some(p.0), p.0);
            }
        }
        take.rests = self.rests.into_iter().filter(|t| t.is_finite()).collect();
        take.window = if self.window.is_finite() { self.window.clamp(TOGETHER_MIN, TOGETHER_MAX) } else { TOGETHER };
        take.only_together = self.only_together;
        take.cover = self.cover;
        take.even = self.even.unwrap_or(false);
        take.drum_span = self.drum_span.filter(|s| s.0.is_finite() && s.1.is_finite());
        take.drums = self.drums.into_iter().filter(|d| take.drum_span.is_some() && d.t.is_finite() && d.strength.is_finite() && (0.0..=duration).contains(&d.t)).collect();
        Some(take)
    }
}

const TAKE_HISTORY: usize = 200;

impl Take {
    pub fn new<P: Copy + Into<Press>>(from: f64, end: f64, presses: &[P]) -> Self {
        let mut t = Take { from, end: end.max(from), window: TOGETHER, only_together: true, even: true, ..Take::default() };
        t.presses = t.clean(presses.iter().map(|p| (*p).into()).collect());
        t
    }

    /// Een bestaande cover als opname, om er een andere hand overheen te spelen. None als er nog
    /// niets op een pad staat.
    pub fn from_cover(map: &SongMap, duration: f64) -> Option<Self> {
        let mut presses: Vec<Press> = Vec::new();
        let mut rests = Vec::new();
        let mut end = 0.0f64;
        for s in &map.slices {
            let pads: Vec<_> = s.groups().filter_map(|g| map.groups.get(g)).filter(|g| g.placed()).collect();
            if pads.is_empty() {
                rests.push(s.start);
            } else {
                end = s.end;
            }
            presses.extend(pads.iter().map(|g| Press::from((s.start, g.page, g.pad))));
        }
        if presses.is_empty() {
            return None;
        }
        // Vingerafdruk (FNV-1a) van wat er waar op een pad staat.
        let mut print = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |v: u64| print = (print ^ v).wrapping_mul(0x0100_0000_01b3);
        for p in &presses {
            add((p.0 * 10_000.0).round() as u64);
            add(p.1 as u64 * 256 + p.2.index() as u64);
        }
        for t in &rests {
            add((t * 10_000.0).round() as u64 + 1);
        }
        let mut t = Take::new(0.0, end.min(duration), &presses);
        t.rests = rests;
        t.cover = Some(print);
        Some(t)
    }

    /// Hoeveel handen er over de eerste opname heen gespeeld zijn.
    pub fn hands(&self) -> u8 {
        self.presses.iter().map(|p| p.3.nr).max().unwrap_or(0)
    }

    /// Een nieuwe hand over de opname heen, gespeeld tot `stop`. Wat dichter dan `window` bij een
    /// moment van de andere hand komt, hoort daarbij; de rest wordt een eigen moment.
    pub fn add_hand(&mut self, played: &[Press], window: f64, stop: f64) {
        self.snapshot();
        let nr = self.hands().saturating_add(1);
        let last = played.iter().map(|p| p.0).fold(0.0f64, f64::max);
        if last >= self.end {
            self.end = stop.max(last);
        }
        self.window = window;
        let mut over: Vec<Press> = played.to_vec();
        for p in &mut over {
            p.3.nr = nr;
        }
        self.lay_over(over);
        self.selected = self.presses.iter().position(|p| p.3.nr == nr);
    }

    /// Een ander verschil dat nog als samen telt. Wat je zelf hebt samengevoegd of losgemaakt
    /// blijft zo. `fresh` = een nieuwe stap in de geschiedenis (niet bij elk stapje van de schuif).
    pub fn set_window(&mut self, window: f64, fresh: bool) {
        if window == self.window {
            return;
        }
        if fresh {
            self.snapshot();
        }
        self.window = window;
        self.lay_hands_again();
    }

    /// De andere handen opnieuw bij de momenten van de eerste leggen.
    fn lay_hands_again(&mut self) {
        let chosen = self.selected.and_then(|i| self.presses.get(i)).copied();
        let (over, base): (Vec<Press>, Vec<Press>) = self.presses.iter().partition(|p| p.3.nr > 0 && p.3.raw.is_some());
        self.presses = base;
        for nr in 1..=over.iter().map(|p| p.3.nr).max().unwrap_or(0) {
            self.lay_over(over.iter().copied().filter(|p| p.3.nr == nr).collect());
        }
        self.selected = chosen.and_then(|c| {
            let same = self.presses.iter().enumerate().filter(|(_, p)| p.2 == c.2 && p.3.nr == c.3.nr);
            same.min_by(|a, b| (a.1.0 - c.0).abs().total_cmp(&(b.1.0 - c.0).abs())).map(|(i, _)| i)
        });
    }

    /// Alles wat je speelde gelijk zetten met het liedje: drums op de drums van het liedje, pads op het raster `q`.
    /// Uit = precies zoals je speelde. Wat je zelf verplaatste blijft staan.
    pub fn set_even(&mut self, on: bool, a: &Analysis, q: RecQuantize) {
        self.snapshot();
        self.lay_even(on, a, q);
    }

    fn lay_even(&mut self, on: bool, a: &Analysis, q: RecQuantize) {
        self.even = on;
        // Per moment: twee momenten mogen door het gelijk zetten nooit samenvallen, dan raak je drukken kwijt.
        let mut order: Vec<usize> = (0..self.presses.len()).filter(|i| self.presses[*i].3.raw.is_some()).collect();
        order.sort_by(|x, y| (self.presses[*x].3.nr, self.presses[*x].3.raw).partial_cmp(&(self.presses[*y].3.nr, self.presses[*y].3.raw)).unwrap_or(std::cmp::Ordering::Equal));
        // Wat je zelf verplaatste ligt vast: dezelfde pad mag daar niet bovenop komen.
        let fixed: Vec<Press> = self.presses.iter().copied().filter(|p| p.3.raw.is_none()).collect();
        // Net iets meer dan het kleinste gat: door afronden vielen ze anders alsnog samen.
        const APART: f64 = MIN_GAP + 1e-6;
        let mut last: Option<(u8, f64, f64)> = None;
        for i in order {
            let Some(raw) = self.presses[i].3.raw else { continue };
            let nr = self.presses[i].3.nr;
            let before = last.filter(|l| l.0 == nr);
            let at = match before {
                Some((_, r, t)) if r == raw => t,
                _ => {
                    let want = if on { quantize_time(a, raw, q).max(self.from) } else { raw };
                    let pad = self.presses[i].2;
                    let want = if fixed.iter().any(|p| p.2 == pad && (p.0 - want).abs() < APART) { raw } else { want };
                    let floor = before.map_or(f64::NEG_INFINITY, |l| l.2 + APART);
                    if want >= floor { want } else { raw.max(floor) }
                }
            };
            last = Some((nr, raw, at));
            self.presses[i].3.grid = at;
            if nr == 0 {
                self.presses[i].0 = at;
            }
        }
        self.end = self.end.max(self.presses.iter().map(|p| p.0).fold(0.0, f64::max));
        let all = std::mem::take(&mut self.presses);
        self.presses = self.clean(all);
        self.lay_hands_again();
    }

    /// Is er iets gespeeld dat gelijk gezet kan worden?
    pub fn can_even(&self) -> bool {
        !self.drums.is_empty() || self.presses.iter().any(|p| p.3.raw.is_some())
    }

    /// Drums erbij die je in `span` speelde. Een drum die je opnieuw speelt vervangt daar wat er stond; de
    /// andere drums blijven.
    pub fn add_drums(&mut self, played: Vec<Stroke>, span: (f64, f64)) {
        if played.is_empty() {
            return;
        }
        let again = |d: &Stroke| (span.0 - 1e-9..=span.1).contains(&d.t) && played.iter().any(|p| p.pad == d.pad && p.kind == d.kind);
        self.drums.retain(|d| !again(d));
        self.drums.extend(played);
        self.drums.sort_by(|x, y| x.t.total_cmp(&y.t));
        self.drum_span = Some(self.drum_span.map_or(span, |s| (s.0.min(span.0), s.1.max(span.1))));
    }

    /// Hoeveel drukken je zelf speelde; de drukken van een bestaande cover eronder tellen niet mee.
    pub fn played(&self) -> usize {
        self.presses.iter().filter(|p| self.cover.is_none() || p.3.nr > 0).count()
    }

    /// Tot waar er in deze opname gespeeld is, pads en drums samen.
    pub fn until(&self) -> f64 {
        self.drum_span.filter(|_| !self.drums.is_empty()).map_or(self.end, |s| s.1.max(self.end))
    }

    /// De laatst gespeelde hand weer weg; de opname eronder blijft zoals hij was.
    pub fn remove_hand(&mut self) -> bool {
        let nr = self.hands();
        if nr == 0 {
            return false;
        }
        self.snapshot();
        self.presses.retain(|p| p.3.nr != nr);
        self.selected = None;
        true
    }

    /// De cover eronder is intussen veranderd: de handen eroverheen op de nieuwe cover leggen.
    pub fn onto(&self, mut base: Take) -> Take {
        base.window = self.window;
        base.only_together = self.only_together;
        (base.drums, base.drum_span, base.even) = (self.drums.clone(), self.drum_span, self.even);
        base.end = base.end.max(self.presses.iter().filter(|p| p.3.nr > 0).map(|p| p.0).fold(0.0, f64::max));
        for nr in 1..=self.hands() {
            let (auto, fixed): (Vec<Press>, Vec<Press>) = self.presses.iter().filter(|p| p.3.nr == nr).partition(|p| p.3.raw.is_some());
            let mut all = std::mem::take(&mut base.presses);
            all.extend(fixed);
            base.presses = base.clean(all);
            base.lay_over(auto);
        }
        base
    }

    /// Momenten waarop een andere hand meespeelt: (samen, los).
    pub fn together(&self) -> (usize, usize) {
        let (mut joined, mut loose) = (0, 0);
        let mut i = 0;
        while i < self.presses.len() {
            let chord = self.chord(i);
            let hands: Vec<u8> = self.presses[chord.clone()].iter().map(|p| p.3.nr).collect();
            if hands.iter().any(|h| *h > 0) {
                if hands.iter().any(|h| *h != hands[0]) {
                    joined += 1;
                } else {
                    loose += 1;
                }
            }
            i = chord.end;
        }
        (joined, loose)
    }

    /// De pagina waar je op songtijd `t` speelt. Halverwege twee momenten wisselt hij al, zodat je
    /// de volgende pads op tijd ziet en een iets te vroege druk op de goede pagina komt.
    pub fn page_at(&self, t: f64) -> u8 {
        let Some(i) = self.at_time(t) else { return self.presses.first().map_or(0, |p| p.1) };
        match self.presses.get(self.chord(i).end) {
            Some(n) if t - self.presses[i].0 >= n.0 - t => n.1,
            _ => self.presses[i].1,
        }
    }

    /// Drukken van één hand (met hun echte tijd) bij de momenten leggen die er al zijn. Elk moment
    /// krijgt hooguit één druk(groep) van deze hand: de dichtstbijzijnde.
    fn lay_over(&mut self, mut over: Vec<Press>) {
        let raw = |p: &Press| p.3.raw.unwrap_or(p.0);
        over.sort_by(|a, b| raw(a).total_cmp(&raw(b)));
        let mut moments: Vec<f64> = self.presses.iter().map(|p| p.0).chain(self.rests.iter().copied()).filter(|t| (self.from..=self.end).contains(t)).collect();
        moments.sort_by(f64::total_cmp);
        moments.dedup();
        // Wat deze hand zelf tegelijk drukte, blijft bij elkaar.
        let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
        for i in 0..over.len() {
            match groups.last_mut() {
                Some(g) if raw(&over[g.start]) == raw(&over[i]) => g.end = i + 1,
                _ => groups.push(i..i + 1),
            }
        }
        let on_pad = |t: f64, pad: Pad| self.presses.iter().any(|p| p.0 == t && p.2 == pad);
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            let at = raw(&over[g.start]);
            let near = moments.partition_point(|m| *m < at - self.window - 1e-9);
            for (k, &m) in moments.iter().enumerate().skip(near).take_while(|(_, m)| **m <= at + self.window + 1e-9) {
                // Dezelfde pad vlak erna is een nieuwe druk, niet samen.
                if !over[g.clone()].iter().any(|q| on_pad(m, q.2)) {
                    pairs.push(((at - m).abs(), gi, k));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut place: Vec<Option<f64>> = vec![None; groups.len()];
        let mut taken = vec![false; moments.len()];
        for (_, gi, k) in pairs {
            if place[gi].is_none() && !taken[k] {
                place[gi] = Some(moments[k]);
                taken[k] = true;
            }
        }
        for (gi, g) in groups.into_iter().enumerate() {
            // Los, maar (op de maat gelegd) zo dicht bij een moment dat er geen stukje tussen past.
            let grid = over[g.start].3.grid;
            let t = place[gi].or_else(|| moments.iter().copied().find(|m| (m - grid).abs() < MIN_GAP)).unwrap_or(grid);
            let page = self.presses.iter().find(|p| p.0 == t).map(|p| p.1);
            for p in &mut over[g] {
                p.0 = t;
                p.1 = page.unwrap_or(p.1);
            }
        }
        let mut all = std::mem::take(&mut self.presses);
        all.extend(over);
        self.presses = self.clean(all);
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
                out.push(Press(chord_at, x.1, x.2, x.3));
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

    fn step(&self) -> Step {
        Step { presses: self.presses.clone(), end: self.end, selected: self.selected, window: self.window, drums: self.drums.clone(), drum_span: self.drum_span, even: self.even }
    }

    fn go_to(&mut self, s: Step) {
        self.presses = s.presses;
        self.end = s.end;
        self.window = s.window;
        (self.drums, self.drum_span, self.even) = (s.drums, s.drum_span, s.even);
        self.selected = s.selected.filter(|i| *i < self.presses.len());
    }

    fn snapshot(&mut self) {
        self.undo.push(self.step());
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
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(self.step());
        self.go_to(s);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(self.step());
        self.go_to(s);
        true
    }

    /// Waar het stukje van druk `i` klinkt: van de druk tot de volgende (of het einde).
    pub fn segment(&self, i: usize) -> Option<(f64, f64)> {
        let p = self.presses.get(i)?;
        let next = self.presses.get(self.chord(i).end).map(|n| n.0).unwrap_or(self.end);
        let rest = self.rests.iter().copied().filter(|r| *r > p.0 + 1e-9).fold(f64::INFINITY, f64::min);
        Some((p.0, next.min(rest).max(p.0)))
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
            p.3.raw = None;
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
            self.presses.insert(chord.end, (t, page, pad).into());
            self.selected = Some(chord.end);
            return Some(chord.end);
        }
        self.snapshot();
        let i = self.presses.partition_point(|p| p.0 < t);
        self.presses.insert(i, (t, page, pad).into());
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
            p.3.raw = None;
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
        for p in &mut self.presses[chord] {
            p.3.raw = None;
        }
        let p = self.presses.remove(i);
        let pos = self.presses.partition_point(|q| q.0 <= nt);
        self.presses.insert(pos, Press(nt, p.1, p.2, p.3));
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
    pub presses: Vec<Press>,
    /// Songtijd waar gestopt is.
    pub end: Option<f64>,
    /// Opnieuw inspelen in een bestaande opname: die opname (de rest erna blijft staan).
    pub punch: Option<Take>,
    /// Een andere hand over deze opname heen: `presses` bevat dan alleen de nieuwe hand.
    pub over: Option<Take>,
    /// Hoeveel drukken van de opname eronder al opgelicht zijn.
    pub shown: usize,
    /// Wacht op de eerste druk op een pad: dan pas begint het liedje (op `from`).
    pub wait_pad: bool,
    /// Echte tijd van de vorige druk in deze opname (vóór het afronden op de maat).
    last_raw: Option<f64>,
}

impl Recording {
    pub fn new(from: f64, now: f64, count_in: f64) -> Self {
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: Vec::new(), end: None, punch: None, over: None, shown: 0, wait_pad: false, last_raw: None }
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
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: kept, end: None, punch: Some(take), over: None, shown: 0, wait_pad: false, last_raw: None }
    }

    /// Het liedje wacht op je eerste druk, in plaats van zelf te beginnen.
    pub fn waiting(self) -> Self {
        Self { wait_pad: true, play_at: f64::INFINITY, ..self }
    }

    /// Een andere hand over `take` heen opnemen: het liedje begint opnieuw en de opname speelt mee.
    pub fn over(take: Take, now: f64, count_in: f64) -> Self {
        let from = take.from;
        Self { over: Some(take), ..Self::new(from, now, count_in) }
    }

    /// Een andere hand over `take` heen vanaf `from`; het liedje wacht op de eerste druk.
    pub fn over_on_first_pad(take: Take, from: f64) -> Self {
        let mut r = Self { over: Some(take), ..Self::on_first_pad(from) };
        r.wait_at(from);
        r
    }

    /// Zolang het liedje nog wacht: een ander startpunt. Vlak bij een moment van de andere hand
    /// wordt dat het startpunt, zodat je eerste druk daar meteen bij hoort.
    pub fn wait_at(&mut self, t: f64) {
        if !self.wait_pad || self.punch.is_some() {
            return;
        }
        self.from = t.max(0.0);
        if let Some(take) = &self.over {
            let near = take.presses.iter().map(|p| p.0).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()));
            self.from = near.filter(|n| (n - t).abs() < 0.5).unwrap_or(self.from);
            self.shown = take.presses.partition_point(|p| p.0 < self.from);
        }
    }

    /// Staan er andere pads in dan toen je begon?
    pub fn has_pads(&self) -> bool {
        match &self.punch {
            Some(take) if self.from >= take.end => self.presses != take.presses,
            Some(take) => self.presses != take.kept_before(self.from),
            None => !self.presses.is_empty(),
        }
    }

    /// Opname klaar, met de drums die je erbij speelde. Speelde je alleen drums, dan blijven de pads van een
    /// opname eronder zoals ze waren. `even` geldt voor een nieuwe opname; een opname eronder houdt zijn keuze.
    pub fn finish_with(mut self, stop: f64, drums: Vec<Stroke>, a: &Analysis, q: RecQuantize, even: bool) -> Take {
        let span = (self.from, stop);
        let mut take = if self.has_pads() {
            let new = self.over.as_ref().or(self.punch.as_ref()).is_none_or(|t| t.cover.is_some() && t.hands() == 0);
            let mut take = self.finish(stop);
            if new {
                take.even = even;
            }
            take
        } else {
            match self.punch.take().or_else(|| self.over.take().filter(|t| t.cover.is_none() || t.hands() > 0)) {
                Some(mut under) => {
                    under.snapshot();
                    under
                }
                None => Take { even, ..Take::new(span.0, stop, &[] as &[Press]) },
            }
        };
        // Alleen drums erbij: de laatste pad van de opname eronder klinkt daardoor niet langer door.
        if take.presses.is_empty() {
            take.end = take.end.max(stop);
        }
        take.add_drums(drums, span);
        let even = take.even;
        take.lay_even(even, a, q);
        take
    }

    /// Opname klaar: een opname om na te kijken. `stop` = songtijd waar gestopt is.
    pub fn finish(self, stop: f64) -> Take {
        if let Some(mut take) = self.over {
            let window = take.window;
            take.add_hand(&self.presses, window, stop);
            return take;
        }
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
        let mut real = t;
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
            real = last.3.raw.unwrap_or(tq);
            if self.presses.iter().rev().take_while(|p| (p.0 - tq).abs() < 1e-9).any(|p| p.1 == page && p.2 == pad) {
                return;
            }
        }
        let hand = Hand { nr: u8::from(self.over.is_some()), raw: Some(real), grid: tq };
        self.presses.push(Press(tq, page, pad, hand));
    }

    /// Een pad bij het vorige moment zetten (samen gedrukt), bijvoorbeeld met Shift+klik op het
    /// scherm. Geeft false als er nog geen druk is of die pad er al bij staat.
    pub fn join_last(&mut self, page: u8, pad: Pad) -> bool {
        let Some(&Press(t, _, _, hand)) = self.presses.last() else { return false };
        if self.end.is_some() || self.presses.iter().rev().take_while(|p| (p.0 - t).abs() < 1e-9).any(|p| p.1 == page && p.2 == pad) {
            return false;
        }
        self.presses.push(Press(t, page, pad, hand));
        true
    }

    /// Verkeerde pad gedrukt: de laatste druk weghalen. Geeft de songtijd terug waar het liedje
    /// opnieuw moet beginnen: `lead` seconden vóór die druk, maar nooit vóór de druk daarvoor
    /// (die blijft staan) of vóór het begin van de opname.
    pub fn undo_last(&mut self, lead: f64) -> Option<(f64, Press)> {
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

    /// "Start bij eerste pad" met de andere hand: de eerste druk hoort bij het moment waar het wachtte.
    #[test]
    fn the_other_hand_can_start_the_song_itself() {
        let a = Analysis { bpm: 120.0, duration: 20.0, beats: (0..40).map(|i| i as f64 * 0.5).collect(), ..Default::default() };
        let first = Take::new(0.0, 10.0, &[(1.0, 0, Pad::grid(0, 0)), (2.0, 0, Pad::grid(1, 0)), (3.0, 0, Pad::grid(2, 0))]);
        let mut r = Recording::over_on_first_pad(first, 1.0);
        assert_eq!((r.from, r.shown), (1.0, 0));
        // Ergens anders beginnen kan tot je eerste druk.
        r.wait_at(2.2);
        assert_eq!((r.from, r.shown), (2.0, 1));
        assert!(r.start_at_pad(50.0));
        r.wait_at(9.0);
        assert_eq!(r.from, 2.0);
        r.press(&a, r.from + (50.0 - r.play_at), 0, Pad::grid(7, 7), RecQuantize::Off);
        r.press(&a, 3.05, 0, Pad::grid(6, 7), RecQuantize::Off);
        let take = r.finish(4.0);
        assert_eq!(take.together(), (2, 0));
        assert_eq!(take.presses.len(), 5);
    }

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

    fn stroke(t: f64, x: u8, kind: DrumKind) -> Stroke {
        Stroke { t, pad: Pad::grid(x, 7), kind, strength: 0.8 }
    }

    /// Tellen om de halve seconde, 20 s lang.
    fn beats() -> Analysis {
        Analysis { bpm: 120.0, duration: 20.0, beats: (0..40).map(|i| f64::from(i) * 0.5).collect(), ..Default::default() }
    }

    fn played(list: &[(f64, u8)]) -> Recording {
        let a = beats();
        let mut r = Recording::new(0.0, 0.0, 0.0);
        r.started = true;
        list.iter().for_each(|&(t, x)| r.press(&a, t, 0, Pad::grid(x, 0), RecQuantize::Off));
        r
    }

    fn at(t: &Take) -> Vec<f64> {
        t.presses.iter().map(|p| p.0).collect()
    }

    #[test]
    fn in_time_and_back_gives_exactly_what_you_played() {
        let a = beats();
        let list = [(0.53, 0), (1.04, 1), (1.13, 2), (1.71, 0)];
        let mut t = played(&list).finish_with(3.0, vec![stroke(1.07, 0, DrumKind::Kick)], &a, RecQuantize::Beat, false);
        let raw: Vec<f64> = list.iter().map(|p| p.0).collect();
        assert_eq!(at(&t), raw);
        t.set_even(true, &a, RecQuantize::Beat);
        assert_eq!((at(&t)[0], at(&t)[1], t.presses.len()), (0.5, 1.0, 4), "op de tel, en niemand raakt kwijt");
        t.set_even(false, &a, RecQuantize::Beat);
        assert_eq!(at(&t), raw);
        assert_eq!(t.drums[0].t, 1.07, "drums houden hun echte tijd");
    }

    #[test]
    fn what_you_moved_yourself_stays_there() {
        let a = beats();
        let mut t = played(&[(0.53, 0), (2.06, 1)]).finish_with(4.0, Vec::new(), &a, RecQuantize::Beat, false);
        t.move_to(1, 2.77);
        t.set_even(true, &a, RecQuantize::Beat);
        assert_eq!(at(&t), [0.5, 2.77]);
    }

    #[test]
    fn recording_only_drums_keeps_the_presses() {
        let a = beats();
        let first = played(&[(0.53, 0), (1.04, 1)]).finish_with(2.0, Vec::new(), &a, RecQuantize::Beat, true);
        let mut more = Recording::punch_in(first.clone(), 2.0, 0.0, 0.0);
        more.started = true;
        let t = more.finish_with(5.0, vec![stroke(3.02, 0, DrumKind::Kick)], &a, RecQuantize::Beat, true);
        assert_eq!((at(&t), t.end), (at(&first), first.end));
        assert_eq!((t.drums.len(), t.until()), (1, 5.0));
        let mut back = t.clone();
        assert!(back.undo());
        assert_eq!(back.drums, first.drums);
    }

    #[test]
    fn playing_a_drum_again_replaces_only_that_drum_there() {
        let mut t = Take::new(0.0, 8.0, &[] as &[Press]);
        t.add_drums(vec![stroke(1.0, 0, DrumKind::Kick), stroke(2.0, 0, DrumKind::Kick), stroke(2.1, 1, DrumKind::Snare), stroke(6.0, 0, DrumKind::Kick)], (0.0, 8.0));
        t.add_drums(vec![stroke(2.4, 0, DrumKind::Kick)], (1.5, 4.0));
        assert_eq!(t.drums.iter().map(|d| (d.t, d.pad.x)).collect::<Vec<_>>(), [(1.0, 1), (2.1, 2), (2.4, 1), (6.0, 1)]);
        assert_eq!(t.drum_span, Some((0.0, 8.0)));
        t.add_drums(Vec::new(), (0.0, 20.0));
        assert_eq!((t.drums.len(), t.drum_span), (4, Some((0.0, 8.0))), "niets gespeeld = niets veranderd");
    }

    #[test]
    fn a_draft_from_before_the_drums_can_still_be_put_in_time() {
        let g = |x: u8| serde_json::to_string(&Pad::grid(x, 2)).unwrap();
        let hand = r#"{"nr":0,"raw":null,"grid":0.0}"#;
        let old = format!(r#"{{"from":0.0,"end":5.0,"presses":[[1.04,0,{},{hand}],[2.53,0,{},{hand}]],"blank":false}}"#, g(1), g(2));
        let mut t = serde_json::from_str::<Draft>(&old).unwrap().into_take(8.0).unwrap();
        assert_eq!((at(&t), t.even, t.can_even()), (vec![1.04, 2.53], false, true));
        t.set_even(true, &beats(), RecQuantize::Beat);
        assert_eq!(at(&t), [1.0, 2.5]);
        t.set_even(false, &beats(), RecQuantize::Beat);
        assert_eq!(at(&t), [1.04, 2.53]);
    }

    #[test]
    fn drums_survive_reopening_a_draft() {
        let mut t = Take::new(1.0, 1.0, &[] as &[Press]);
        t.add_drums(vec![stroke(1.5, 0, DrumKind::Kick)], (1.0, 3.0));
        let d = Draft::from_take(&t, false);
        let back = serde_json::from_slice::<Draft>(&serde_json::to_vec(&d).unwrap()).unwrap().into_take(8.0).unwrap();
        assert!(d.matches(&back, false));
        assert_eq!((back.drums, back.drum_span), (t.drums, t.drum_span));
    }

    /// Een andere hand: (echte tijd, pad), zonder op de maat te leggen.
    fn hand(list: &[(f64, Pad)]) -> Vec<Press> {
        list.iter().map(|&(t, p)| Press(t, 0, p, Hand { nr: 1, raw: Some(t), grid: t })).collect()
    }

    #[test]
    fn another_hand_joins_what_was_pressed_at_nearly_the_same_time() {
        let g = Pad::grid;
        // Het voorbeeld: 0,06 s verschil = samen, 0,40 s = allebei los, en een druk ertussen is los.
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, g(0, 0)), (2.0, 0, g(1, 1)), (3.0, 0, g(2, 0))]);
        t.add_hand(&hand(&[(1.06, g(5, 2)), (2.5, g(6, 3)), (3.4, g(7, 4))]), 0.15, 9.0);
        assert_eq!(t.presses, [(1.0, 0, g(0, 0)), (1.0, 0, g(5, 2)), (2.0, 0, g(1, 1)), (2.5, 0, g(6, 3)), (3.0, 0, g(2, 0)), (3.4, 0, g(7, 4))]);
        assert_eq!((t.together(), t.hands(), t.end), ((1, 2), 1, 10.0));
        // De schuif: strenger = los, ruimer = weer samen; de eerste hand verandert nooit.
        t.set_window(0.05, true);
        assert_eq!((t.together(), t.presses[1].0), ((0, 3), 1.06));
        t.set_window(0.2, false);
        assert_eq!(t.together(), (1, 2));
        assert!(t.undo(), "de hele beweging van de schuif is één stap");
        assert_eq!((t.window, t.together()), (0.15, (1, 2)));
        // Alleen die hand weer weg.
        assert!(t.remove_hand());
        assert_eq!(t.presses, [(1.0, 0, g(0, 0)), (2.0, 0, g(1, 1)), (3.0, 0, g(2, 0))]);
        assert!(!t.remove_hand());
    }

    #[test]
    fn your_own_choice_survives_the_slider() {
        let g = Pad::grid;
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, g(0, 0)), (2.0, 0, g(1, 1))]);
        t.add_hand(&hand(&[(1.06, g(5, 2)), (2.25, g(6, 3))]), 0.15, 9.0);
        assert!(t.split(1), "zelf losgemaakt");
        let k = t.presses.iter().position(|p| p.2 == g(6, 3)).unwrap();
        assert!(t.join_prev(k), "zelf samengevoegd");
        assert_eq!(t.together(), (1, 1));
        t.set_window(0.3, true);
        t.set_window(0.05, true);
        assert_eq!(t.together(), (1, 1));
        assert!(t.presses.iter().any(|p| *p == (2.0, 0, g(6, 3))));
    }

    #[test]
    fn each_moment_takes_one_press_and_a_chord_stays_whole() {
        let g = Pad::grid;
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, g(0, 0)), (4.0, 0, g(0, 1))]);
        // Twee snelle drukken bij één moment: de dichtstbijzijnde hoort erbij, de ander is los.
        // Daarna drukt deze hand twee pads tegelijk: die gaan samen mee.
        let mut over = hand(&[(1.02, g(5, 0)), (1.13, g(6, 0)), (4.1, g(5, 1)), (4.1, g(6, 1))]);
        over.reverse();
        t.add_hand(&over, 0.15, 9.0);
        assert_eq!(t.chord(0).len(), 2);
        assert_eq!(t.presses[2], (1.13, 0, g(6, 0)));
        assert_eq!(t.presses[3..].iter().map(|p| p.0).collect::<Vec<_>>(), [4.0, 4.0, 4.0]);
        // Dezelfde pad nog een keer is een nieuwe druk, niet samen met zichzelf.
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, g(0, 0))]);
        t.add_hand(&hand(&[(1.1, g(0, 0))]), 0.15, 9.0);
        assert_eq!((t.presses.len(), t.together()), (2, (0, 1)));
        // Een derde laag kan ook, en telt bij het moment van de eerste twee.
        let mut t = Take::new(0.0, 10.0, &[(1.0, 0, g(0, 0))]);
        t.add_hand(&hand(&[(1.1, g(1, 0))]), 0.15, 9.0);
        t.add_hand(&hand(&[(0.95, g(2, 0))]), 0.15, 9.0);
        assert_eq!((t.hands(), t.chord(0).len(), t.together()), (2, 3, (1, 0)));
    }

    #[test]
    fn the_page_follows_the_first_hand() {
        let g = Pad::grid;
        let t = Take::new(0.0, 10.0, &[(1.0, 2, g(0, 0)), (3.0, 1, g(0, 0))]);
        assert_eq!([t.page_at(0.1), t.page_at(1.9), t.page_at(2.1), t.page_at(9.0)], [2, 2, 1, 1]);
    }

    #[test]
    fn recording_another_hand_keeps_the_first_and_compares_real_times() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let g = Pad::grid;
        let half = a.beats[4] + (a.beats[5] - a.beats[4]) / 2.0;
        let base = Take::new(0.0, 6.0, &[(a.beats[4], 0, g(0, 0)), (half, 0, g(1, 0))]);
        let mut r = Recording::over(base, 0.0, 0.0);
        r.started = true;
        // Bijna gelijk met de eerste hand, en een losse druk vlak voor een tel.
        r.press(&a, a.beats[4] + 0.05, 0, g(5, 0), RecQuantize::Half);
        r.press(&a, a.beats[6] - 0.02, 0, g(6, 0), RecQuantize::Half);
        let t = r.finish(5.0);
        assert_eq!((t.together(), t.end), ((1, 1), 6.0));
        assert_eq!(t.presses[1], (a.beats[4], 0, g(5, 0)));
        assert!((t.presses[3].0 - a.beats[6]).abs() < 1e-9, "los = op de maat");
        assert_eq!(t.presses[3].3.nr, 1);
    }

    #[test]
    fn old_and_new_drafts_load() {
        let g = serde_json::to_string(&Pad::grid(1, 2)).unwrap();
        let old = format!(r#"{{"from":0.0,"end":5.0,"presses":[[1.5,0,{g}]],"blank":true}}"#);
        let mut t = serde_json::from_str::<Draft>(&old).unwrap().into_take(8.0).unwrap();
        assert_eq!(t.presses, [(1.5, 0, Pad::grid(1, 2))]);
        assert_eq!((t.window, t.hands()), (TOGETHER, 0));
        t.add_hand(&hand(&[(1.6, Pad::grid(4, 4))]), 0.2, 5.0);
        t.only_together = false;
        let d = Draft::from_take(&t, false);
        let mut back = serde_json::from_slice::<Draft>(&serde_json::to_vec(&d).unwrap()).unwrap().into_take(8.0).unwrap();
        assert!(d.matches(&back, false));
        back.set_window(0.05, true);
        assert_eq!(back.together(), (0, 1), "de schuif werkt ook na opnieuw openen");
    }

    #[test]
    fn another_hand_over_an_existing_cover_changes_nothing_else() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        let mut m = crate::song::map::generate(&a, crate::song::map::Difficulty::Normal);
        // Een stukje midden in het liedje staat op geen pad.
        let k = 3;
        let alone = m.groups.len();
        let mut g = m.groups[m.slices[k].group].clone();
        g.page = crate::song::map::UNPLACED;
        m.groups.push(g);
        m.slices[k].group = alone;
        m.remove_unused_groups();
        let shape = |m: &SongMap| -> Vec<(i64, Vec<(u8, Pad)>)> {
            m.slices.iter().map(|s| ((s.start * 1e4).round() as i64, s.groups().map(|g| &m.groups[g]).filter(|g| g.placed()).map(|g| (g.page, g.pad)).collect())).collect()
        };
        let before = shape(&m);
        let free = (0..64).map(|i| Pad::grid(i % 8, i / 8)).find(|p| (0..8).all(|pg| m.group_at(pg, *p).is_none())).unwrap();
        let mut t = Take::from_cover(&m, a.duration).unwrap();
        assert_eq!(t.cover, Take::from_cover(&m, a.duration).unwrap().cover);
        // Zonder nieuwe drukken komt precies dezelfde cover terug.
        let plain = |t: &Take| t.presses.iter().map(Press::plain).collect::<Vec<_>>();
        let mut same = m.clone();
        assert!(same.apply_take(&plain(&t), &t.rests, t.end, &a, Default::default()));
        assert_eq!(shape(&same), before);
        // Eén druk samen met stukje 1, en één op het stukje dat nog nergens stond.
        t.add_hand(&hand(&[(m.slices[1].start + 0.05, free), (m.slices[k].start + 0.05, free)]), 0.15, a.duration);
        let mut new = m.clone();
        assert!(new.apply_take(&plain(&t), &t.rests, t.end, &a, Default::default()));
        let after = shape(&new);
        assert_eq!(after.len(), before.len());
        for (i, (b, n)) in before.iter().zip(&after).enumerate() {
            let mut want = b.1.clone();
            if i == 1 || i == k {
                want.push((n.1.last().unwrap().0, free));
            }
            assert_eq!((b.0, &want), (n.0, &n.1), "stukje {i}");
        }
        assert_ne!(Take::from_cover(&new, a.duration).unwrap().cover, t.cover);
    }
}
