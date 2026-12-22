//! Live loopen: vakjes opnemen, starten en stoppen, altijd op de maat.
//!
//! Hier zit alleen de logica, zonder geluid of scherm: je geeft door wat er gedrukt of gespeeld
//! wordt en op welke tel, en krijgt opdrachten voor de speler terug.

use super::{BAR, BPM_RANGE, Clip, Content, Note, Pattern, SLOTS, Session, Voice};
use std::collections::HashMap;

/// Iets voor de sporenspeler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// De tijd laten lopen vanaf deze tel.
    Start(f64),
    Stop,
    /// Op tel `at` vakje `slot` starten (begin van de loop op `origin`), of het spoor stil (`None`).
    Launch {
        lane: usize,
        at: f64,
        slot: Option<(usize, f64)>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LaneState {
    /// Vakje dat klinkt en de tel waarop zijn begin ligt.
    pub playing: Option<(usize, f64)>,
    /// Wat er op een volgende maat gebeurt.
    pub next: Option<(f64, Option<(usize, f64)>)>,
}

/// Een opname in een vakje.
#[derive(Clone, Debug)]
pub struct Rec {
    pub lane: usize,
    pub slot: usize,
    /// Tel waarop hij begint; `None` = wacht op je eerste noot (vrij tempo).
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// Zonder tempo: de tijden zijn seconden tot de loop dicht is.
    pub free: bool,
    /// Geluid van de line-in in plaats van noten.
    pub audio: bool,
    notes: Vec<Note>,
    open: HashMap<(u8, u8), (f64, u8)>,
    voices: Vec<Voice>,
}

impl Rec {
    /// Wat er tot nu toe in staat, als loop van `period` tellen. Noten die nog vast zijn lopen tot `now`.
    fn pattern(&self, from: f64, period: f64, now: f64) -> Pattern {
        let held = self.open.iter().map(|((key, ch), (at, vel))| Note { at: *at, len: now - at, key: *key, vel: *vel, ch: *ch });
        let mut notes: Vec<Note> = self
            .notes
            .iter()
            .copied()
            .chain(held)
            .filter_map(|mut n| {
                n.at -= from;
                // Net vóór de maat ingezet hoort bij de eerste tel.
                if n.at < 0.0 {
                    if n.at < -EARLY {
                        return None;
                    }
                    n.len += n.at;
                    n.at = 0.0;
                }
                // Net te vroeg voor het einde: dat is de eerste tel van de volgende ronde.
                if n.at > period - 0.12 && self.to.is_some() {
                    n.at = 0.0;
                }
                (n.at < period).then(|| Note { len: n.len.clamp(0.05, period), ..n })
            })
            .collect();
        notes.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
        // Dezelfde toets op hetzelfde moment (te vroeg gespeeld én aan het einde) is er één.
        notes.dedup_by(|a, b| a.key == b.key && a.ch == b.ch && (a.at - b.at).abs() < 0.06);
        Pattern { period, notes, voices: self.voices.clone() }
    }
}

/// Een stuk dat tijdens "opnemen naar de tijdlijn" klonk.
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    lane: usize,
    clip: Clip,
    origin: f64,
    from: f64,
    to: Option<f64>,
}

/// Zoveel tellen vóór de maat telt nog als op de maat.
const EARLY: f64 = 0.45;
/// Zoveel tellen na de maat telt drukken nog voor díe maat.
const LATE: f64 = 0.35;

#[derive(Default)]
pub struct Looper {
    pub lanes: Vec<LaneState>,
    pub rec: Option<Rec>,
    /// Wat er klonk toen je stopte, om verder te gaan.
    resume: Vec<(usize, usize)>,
    log: Option<(f64, Vec<Heard>)>,
    /// Er is iets aan de sessie veranderd dat bewaard en opnieuw uitgerekend moet worden.
    pub changed: bool,
}

impl Looper {
    fn lane(&mut self, i: usize) -> &mut LaneState {
        if self.lanes.len() <= i {
            self.lanes.resize(i + 1, LaneState::default());
        }
        &mut self.lanes[i]
    }

    /// Eerstvolgende maat; net erna drukken telt nog voor de maat die net begon.
    fn bar(now: f64) -> f64 {
        let last = (now / BAR).floor() * BAR;
        if now - last <= LATE { last } else { last + BAR }
    }

    fn launch(&mut self, s: &Session, lane: usize, at: f64, slot: Option<(usize, f64)>) -> Order {
        self.lane(lane).next = Some((at, slot));
        self.heard(s, lane, at, slot);
        Order::Launch { lane, at, slot }
    }

    /// Een vakje indrukken. `now` = tel waar de speler is (`None` = stil); `click` = metronoom aan;
    /// `audio` = het spoor neemt de line-in op.
    pub fn press(&mut self, s: &Session, lane: usize, slot: usize, now: Option<f64>, click: bool, audio: bool) -> Vec<Order> {
        if slot >= SLOTS || lane >= s.lanes.len() {
            return Vec::new();
        }
        if let Some(r) = &self.rec {
            if (r.lane, r.slot) == (lane, slot) {
                return self.close(s, now);
            }
            // Eén opname tegelijk: een ander vakje sluit hem eerst af.
            if s.lanes[lane].slot(slot).is_none() {
                return self.close(s, now);
            }
        }
        if s.lanes[lane].slot(slot).is_none() {
            return self.record(s, lane, slot, now, click, audio);
        }
        let Some(now) = now else {
            // Stil: meteen beginnen bij het begin.
            let o = self.launch(s, lane, 0.0, Some((slot, 0.0)));
            return vec![o, Order::Start(0.0)];
        };
        let at = Self::bar(now);
        let st = *self.lane(lane);
        let on = match st.next {
            Some((_, x)) => x.map(|x| x.0),
            None => st.playing.map(|x| x.0),
        };
        let what = (on != Some(slot)).then_some((slot, at));
        // Stoppen kan niet met terugwerkende kracht.
        let at = if what.is_none() { at.max(now) } else { at };
        vec![self.launch(s, lane, at, what)]
    }

    fn record(&mut self, s: &Session, lane: usize, slot: usize, now: Option<f64>, click: bool, audio: bool) -> Vec<Order> {
        let mut rec = Rec { lane, slot, from: None, to: None, free: false, audio, notes: Vec::new(), open: HashMap::new(), voices: Vec::new() };
        let mut orders = Vec::new();
        match now {
            // Nog niets om op mee te spelen: je speelt vrij en het tempo volgt uit wat je speelt.
            None if !click && !s.has_loops() => rec.free = true,
            // Eén maat aftellen.
            None => {
                orders = self.start(s);
                rec.from = Some(BAR);
            }
            Some(now) => {
                let at = Self::bar(now);
                rec.from = Some(if at < now - 0.1 { at + BAR } else { at });
            }
        }
        if rec.free && audio {
            rec.from = Some(0.0);
        }
        // Wat er op dit spoor speelde maakt plaats.
        if let Some(from) = rec.from
            && now.is_some()
            && self.lane(lane).playing.is_some()
        {
            orders.push(self.launch(s, lane, from, None));
        }
        self.rec = Some(rec);
        orders
    }

    /// De opname sluiten: hij loopt door tot het einde van de maat en speelt dan meteen mee.
    fn close(&mut self, s: &Session, now: Option<f64>) -> Vec<Order> {
        let Some(r) = &mut self.rec else { return Vec::new() };
        if r.free {
            return Vec::new(); // zie `close_free`
        }
        let (Some(from), Some(now)) = (r.from, now) else {
            self.rec = None;
            return Vec::new();
        };
        if r.to.is_some() {
            return Vec::new();
        }
        if now < from + LATE {
            // Nog niet begonnen: toch maar niet.
            self.rec = None;
            return Vec::new();
        }
        let to = Self::bar(now).max(from + BAR);
        r.to = Some(to);
        let (lane, slot) = (r.lane, r.slot);
        vec![self.launch(s, lane, to, Some((slot, to)))]
    }

    /// Een vrije opname sluiten: `secs` seconden na de eerste noot. Zet het tempo van de sessie.
    pub fn close_free(&mut self, s: &mut Session, secs: f64) -> Vec<Order> {
        let Some(r) = self.rec.take_if(|r| r.free) else { return Vec::new() };
        if r.from.is_none() || secs < 0.8 {
            return Vec::new();
        }
        let (bars, bpm) = guess_tempo(secs, s.bpm);
        s.bpm = bpm;
        let f = bpm / 60.0;
        let period = f64::from(bars) * BAR;
        if !r.audio {
            let mut scaled = Rec { to: Some(period), ..r.clone() };
            for n in &mut scaled.notes {
                n.at *= f;
                n.len *= f;
            }
            for v in scaled.open.values_mut() {
                v.0 *= f;
            }
            self.fill(s, &r, scaled.pattern(0.0, period, secs * f));
        } else {
            self.rec = None;
        }
        let o = self.launch(s, r.lane, 0.0, Some((r.slot, 0.0)));
        vec![o, Order::Start(0.0)]
    }

    fn fill(&mut self, s: &mut Session, r: &Rec, p: Pattern) {
        let name = format!("{} {}", s.lanes[r.lane].name, r.slot + 1);
        let len = p.period;
        s.set_slot(r.lane, r.slot, (!p.notes.is_empty()).then(|| Clip::new(name, 0.0, len, Content::Notes(p))));
        self.changed = true;
    }

    /// Opnemen of de loop in dit vakje weghalen.
    pub fn clear(&mut self, s: &mut Session, lane: usize, slot: usize, now: Option<f64>) -> Vec<Order> {
        if self.rec.as_ref().is_some_and(|r| (r.lane, r.slot) == (lane, slot)) {
            self.rec = None;
        }
        let mut orders = Vec::new();
        let st = *self.lane(lane);
        if st.playing.is_some_and(|p| p.0 == slot) || st.next.is_some_and(|n| n.1.is_some_and(|p| p.0 == slot)) {
            orders.push(self.launch(s, lane, now.unwrap_or(0.0), None));
            *self.lane(lane) = LaneState::default();
        }
        if s.lanes.get(lane).and_then(|l| l.slot(slot)).is_some() {
            s.set_slot(lane, slot, None);
            self.changed = true;
        }
        orders
    }

    /// Spelen: verder met wat er klonk, of met het eerste gevulde vakje van elk spoor.
    pub fn start(&mut self, s: &Session) -> Vec<Order> {
        let mut what: Vec<(usize, usize)> = self.resume.iter().copied().filter(|(l, k)| s.lanes.get(*l).and_then(|x| x.slot(*k)).is_some()).collect();
        if what.is_empty() {
            what = s.lanes.iter().enumerate().filter_map(|(i, l)| Some((i, (0..SLOTS).find(|k| l.slot(*k).is_some())?))).collect();
        }
        let mut orders: Vec<Order> = what.into_iter().map(|(l, k)| self.launch(s, l, 0.0, Some((k, 0.0)))).collect();
        orders.push(Order::Start(0.0));
        orders
    }

    /// Alles stil.
    pub fn stop(&mut self, now: f64) -> Vec<Order> {
        self.resume = self.lanes.iter().enumerate().filter_map(|(i, l)| Some((i, l.next.map_or(l.playing, |n| n.1)?.0))).collect();
        self.lanes.clear();
        self.rec = None;
        if let Some((_, heard)) = &mut self.log {
            heard.retain(|h| h.from < now);
            heard.iter_mut().filter(|h| h.to.is_none_or(|t| t > now)).for_each(|h| h.to = Some(now));
        }
        vec![Order::Stop]
    }

    /// Alles vergeten (andere sessie).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// De tijd is verder: wat op de maat stond gaat nu in.
    pub fn advance(&mut self, s: &mut Session, now: f64) {
        for l in &mut self.lanes {
            if let Some((at, what)) = l.next
                && now >= at
            {
                l.playing = what;
                l.next = None;
            }
        }
        // Iets later sluiten dan de maat: noten die nog onderweg zijn horen er ook bij.
        if let Some(r) = self.rec.clone()
            && let (Some(from), Some(to), false) = (r.from, r.to, r.audio)
            && now >= to + 0.1
        {
            self.rec = None;
            self.fill(s, &r, r.pattern(from, to - from, to));
            if s.lanes[r.lane].slot(r.slot).is_none() {
                // Niets gespeeld: het vakje blijft leeg.
                *self.lane(r.lane) = LaneState::default();
            }
        }
    }

    /// De loop alvast klaarzetten vlak voordat hij dichtgaat, zodat hij zonder gat begint.
    pub fn preview(&mut self, s: &mut Session, now: f64) {
        if let Some(r) = self.rec.clone()
            && let (Some(from), Some(to), false) = (r.from, r.to, r.audio)
        {
            self.fill(s, &r, r.pattern(from, to - from, now));
        }
    }

    /// Een opname van de line-in is klaar (van tel `from` tot `to`).
    pub fn audio_done(&mut self, s: &mut Session, clip: Clip) {
        if let Some(r) = self.rec.take() {
            s.set_slot(r.lane, r.slot, Some(clip));
            self.changed = true;
        }
    }

    /// Een noot die je speelt op spoor `lane` (`at` in tellen, of seconden bij vrij opnemen).
    pub fn note_on(&mut self, lane: usize, at: f64, key: u8, vel: u8, ch: u8) {
        let Some(r) = self.rec.as_mut().filter(|r| r.lane == lane && !r.audio) else { return };
        if r.free && r.from.is_none() {
            r.from = Some(0.0);
        }
        r.open.insert((key, ch), (at, vel));
    }

    pub fn note_off(&mut self, lane: usize, at: f64, key: u8, ch: u8) {
        let Some(r) = self.rec.as_mut().filter(|r| r.lane == lane) else { return };
        if let Some((from, vel)) = r.open.remove(&(key, ch)) {
            r.notes.push(Note { at: from, len: (at - from).max(0.05), key, vel, ch });
        }
    }

    /// Met welke klanken het keyboard nu speelt.
    pub fn voices(&mut self, v: Vec<Voice>) {
        if let Some(r) = &mut self.rec {
            r.voices = v;
        }
    }

    /// Een noot toevoegen aan de loop die al speelt ("erbij opnemen").
    #[allow(clippy::too_many_arguments)]
    pub fn overdub(&mut self, s: &mut Session, lane: usize, from: f64, len: f64, key: u8, vel: u8, ch: u8) -> bool {
        let Some((slot, origin)) = self.lanes.get(lane).and_then(|l| l.playing) else { return false };
        let Some(Some(Clip { content: Content::Notes(p), .. })) = s.lanes.get_mut(lane).and_then(|l| l.slots.get_mut(slot)) else { return false };
        if p.period < 0.05 {
            return false;
        }
        let at = (from - origin).rem_euclid(p.period);
        p.notes.push(Note { at, len: len.clamp(0.05, p.period), key, vel, ch });
        p.notes.sort_by(|a, b| a.at.total_cmp(&b.at));
        self.changed = true;
        true
    }

    // ---------- opnemen naar de tijdlijn ----------

    pub fn logging(&self) -> bool {
        self.log.is_some()
    }

    /// Vanaf nu onthouden wat er klinkt.
    pub fn log_start(&mut self, s: &Session, now: f64) {
        let mut heard = Vec::new();
        for (lane, l) in self.lanes.iter().enumerate() {
            if let Some((slot, origin)) = l.playing
                && let Some(c) = s.lanes.get(lane).and_then(|x| x.slot(slot))
            {
                heard.push(Heard { lane, clip: c.clone(), origin, from: now, to: None });
            }
        }
        self.log = Some((now, heard));
    }

    fn heard(&mut self, s: &Session, lane: usize, at: f64, what: Option<(usize, f64)>) {
        let Some((_, heard)) = &mut self.log else { return };
        heard.retain(|h| !(h.lane == lane && h.from >= at));
        heard.iter_mut().filter(|h| h.lane == lane && h.to.is_none_or(|t| t > at)).for_each(|h| h.to = Some(at));
        if let Some((slot, origin)) = what {
            // Van een opname die nog loopt is de inhoud er straks pas; zie `log_stop`.
            let clip = s.lanes[lane].slot(slot).cloned().unwrap_or_else(|| Clip::new("", slot as f64, 0.0, Content::Notes(Pattern::default())));
            heard.push(Heard { lane, clip, origin, from: at, to: None });
        }
    }

    /// Klaar: alles wat klonk als clips op de tijdlijn, vanaf tel `place`. Geeft het aantal clips.
    pub fn log_stop(&mut self, s: &mut Session, now: f64, place: f64) -> usize {
        let Some((start, heard)) = self.log.take() else { return 0 };
        let start = (start / BAR).floor() * BAR;
        let mut n = 0;
        for h in heard {
            let to = h.to.unwrap_or(now).min(now);
            let mut clip = if h.clip.len > 0.0 {
                h.clip
            } else {
                match s.lanes.get(h.lane).and_then(|l| l.slot(h.clip.start as usize)) {
                    Some(c) => c.clone(),
                    None => continue,
                }
            };
            if to - h.from < 0.25 || clip.period() <= 0.0 {
                continue;
            }
            clip.offset = (clip.offset + h.from - h.origin).rem_euclid(clip.period());
            clip.start = place + h.from - start;
            clip.len = to - h.from;
            s.place(h.lane, clip);
            n += 1;
        }
        n
    }
}

/// Hoeveel maten en welk tempo bij een vrij gespeelde loop van `secs` seconden horen. Het tempo dat
/// het dichtst bij `near` ligt wint, met een lichte voorkeur voor gewone lengtes.
pub fn guess_tempo(secs: f64, near: f64) -> (u32, f64) {
    let near = if BPM_RANGE.contains(&near) { near } else { 110.0 };
    let mut best = (1, 120.0, f64::MAX);
    for (bars, extra) in [(1u32, 0.05), (2, 0.0), (4, 0.0), (8, 0.05), (16, 0.1), (3, 0.6), (6, 0.6)] {
        let bpm = f64::from(bars) * BAR * 60.0 / secs;
        if !(60.0..=180.0).contains(&bpm) {
            continue;
        }
        let cost = (bpm / near).ln().abs() + extra;
        if cost < best.2 {
            best = (bars, bpm, cost);
        }
    }
    if best.2 == f64::MAX {
        // Heel kort of heel lang: zoveel maten als er bij het huidige tempo passen.
        let bars = (secs * near / 60.0 / BAR).round().max(1.0);
        return (bars as u32, (bars * BAR * 60.0 / secs).clamp(*BPM_RANGE.start(), *BPM_RANGE.end()));
    }
    (best.0, best.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> Session {
        let mut s = Session::fresh("t");
        let p = Pattern { period: 4.0, notes: vec![Note { at: 0.0, len: 1.0, key: 36, vel: 100, ch: 0 }], voices: vec![] };
        for lane in 0..2 {
            for slot in 0..2 {
                s.set_slot(lane, slot, Some(Clip::new(format!("{lane}{slot}"), 0.0, 4.0, Content::Notes(p.clone()))));
            }
        }
        s
    }

    fn play(l: &mut Looper, s: &mut Session, beats: std::ops::Range<i32>) {
        for k in beats {
            l.advance(s, f64::from(k) * 0.1);
        }
    }

    #[test]
    fn slots_start_and_stop_on_the_bar() {
        let mut s = filled();
        let mut l = Looper::default();
        let o = l.press(&s, 0, 0, None, false, false);
        assert_eq!(o, [Order::Launch { lane: 0, at: 0.0, slot: Some((0, 0.0)) }, Order::Start(0.0)], "stil: meteen beginnen");
        play(&mut l, &mut s, 0..20);
        assert_eq!(l.press(&s, 1, 1, Some(2.0), false, false), [Order::Launch { lane: 1, at: 4.0, slot: Some((1, 4.0)) }]);
        assert_eq!(l.lanes[1], LaneState { playing: None, next: Some((4.0, Some((1, 4.0)))) });
        // Toch niet: nog een keer drukken haalt hem weer uit de wachtrij.
        l.press(&s, 1, 1, Some(2.5), false, false);
        l.press(&s, 1, 1, Some(2.6), false, false);
        play(&mut l, &mut s, 20..45);
        assert_eq!(l.lanes[1].playing, Some((1, 4.0)));
        // Net na de maat drukken telt nog voor die maat, en loopt gelijk.
        assert_eq!(l.press(&s, 0, 1, Some(8.2), false, false), [Order::Launch { lane: 0, at: 8.0, slot: Some((1, 8.0)) }]);
        play(&mut l, &mut s, 82..84);
        assert_eq!(l.press(&s, 0, 1, Some(9.0), false, false), [Order::Launch { lane: 0, at: 12.0, slot: None }]);
    }

    #[test]
    fn recording_waits_for_the_bar_and_loops_right_away() {
        let mut s = filled();
        let mut l = Looper::default();
        l.press(&s, 0, 0, None, false, false);
        assert!(l.press(&s, 2, 0, Some(5.0), false, false).is_empty());
        assert_eq!(l.rec.as_ref().unwrap().from, Some(8.0));
        l.note_on(2, 7.9, 60, 90, 0); // iets te vroeg: hoort op de eerste tel
        l.note_off(2, 9.0, 60, 0);
        l.note_on(2, 10.0, 64, 90, 0);
        l.note_off(2, 10.5, 64, 0);
        l.note_on(2, 14.0, 67, 90, 0);
        assert_eq!(l.press(&s, 2, 0, Some(14.5), false, false), [Order::Launch { lane: 2, at: 16.0, slot: Some((0, 16.0)) }]);
        l.preview(&mut s, 15.0);
        assert!(s.lanes[2].slot(0).is_some(), "staat alvast klaar");
        l.note_on(2, 15.95, 60, 90, 0); // net te vroeg voor de volgende ronde
        l.advance(&mut s, 16.2);
        let p = s.lanes[2].slot(0).unwrap().notes().unwrap().clone();
        assert_eq!(p.period, 8.0);
        let keys: Vec<(u8, f64)> = p.notes.iter().map(|n| (n.key, n.at)).collect();
        assert_eq!(keys, [(60, 0.0), (64, 2.0), (67, 6.0)]);
        assert!((p.notes[2].len - 2.0).abs() < 1e-9, "een vastgehouden noot loopt tot het einde");
        assert_eq!(l.lanes[2].playing, Some((0, 16.0)));
        assert!(l.rec.is_none());
    }

    #[test]
    fn the_first_loop_sets_the_tempo() {
        let mut s = Session::fresh("t");
        let mut l = Looper::default();
        assert!(l.press(&s, 2, 0, None, false, false).is_empty(), "wacht op je eerste noot");
        assert!(l.rec.as_ref().unwrap().free && l.rec.as_ref().unwrap().from.is_none());
        l.note_on(2, 0.0, 60, 90, 0);
        l.note_off(2, 0.4, 60, 0);
        l.note_on(2, 4.0, 64, 90, 0);
        l.note_off(2, 4.5, 64, 0);
        let o = l.close_free(&mut s, 8.0);
        assert_eq!(o.last(), Some(&Order::Start(0.0)));
        assert!((s.bpm - 120.0).abs() < 1e-9);
        let p = s.lanes[2].slot(0).unwrap().notes().unwrap();
        assert_eq!((p.period, p.notes[1].at), (16.0, 8.0));
        // Met de metronoom aan (of als er al loops zijn) telt PadPlay eerst een maat af.
        let mut l = Looper::default();
        assert_eq!(l.press(&Session::fresh("x"), 0, 0, None, true, false), [Order::Start(0.0)]);
        assert_eq!(l.rec.as_ref().unwrap().from, Some(4.0));
    }

    #[test]
    fn tempo_guesses_are_musical() {
        assert_eq!(guess_tempo(8.0, 120.0), (4, 120.0));
        assert_eq!(guess_tempo(8.0, 60.0), (2, 60.0));
        let (bars, bpm) = guess_tempo(2.2, 120.0);
        assert!(bars == 1 && (bpm - 109.09).abs() < 0.1);
        assert!(guess_tempo(300.0, 120.0).1.is_finite() && BPM_RANGE.contains(&guess_tempo(0.9, 120.0).1));
    }

    #[test]
    fn overdub_adds_to_the_playing_loop() {
        let mut s = filled();
        let mut l = Looper::default();
        l.press(&s, 0, 0, None, false, false);
        l.advance(&mut s, 0.1);
        assert!(l.overdub(&mut s, 0, 10.5, 0.2, 38, 80, 9));
        let p = s.lanes[0].slot(0).unwrap().notes().unwrap();
        assert_eq!(p.notes.last().map(|n| (n.key, n.at)), Some((38, 2.5)));
        assert!(!l.overdub(&mut s, 1, 1.0, 0.2, 38, 80, 9), "dat spoor speelt niet");
    }

    #[test]
    fn a_performance_lands_on_the_timeline() {
        let mut s = filled();
        let mut l = Looper::default();
        l.press(&s, 0, 0, None, false, false);
        l.advance(&mut s, 0.1);
        l.log_start(&s, 0.1);
        l.press(&s, 1, 0, Some(6.0), false, false); // vanaf 8
        l.advance(&mut s, 8.0);
        l.press(&s, 0, 0, Some(10.0), false, false); // stopt op 12
        l.advance(&mut s, 12.0);
        assert_eq!(l.log_stop(&mut s, 16.0, 32.0), 2);
        let c = &s.lanes[0].clips[0];
        assert!((c.start - 32.1).abs() < 1e-9 && (c.end() - 44.0).abs() < 1e-9 && (c.offset - 0.1).abs() < 1e-9);
        let c = &s.lanes[1].clips[0];
        assert_eq!((c.start, c.len, c.offset), (40.0, 8.0, 0.0));
    }

    #[test]
    fn stop_remembers_what_played() {
        let mut s = filled();
        let mut l = Looper::default();
        l.press(&s, 1, 1, None, false, false);
        l.advance(&mut s, 0.1);
        assert_eq!(l.stop(5.0), [Order::Stop]);
        assert_eq!(l.start(&s), [Order::Launch { lane: 1, at: 0.0, slot: Some((1, 0.0)) }, Order::Start(0.0)]);
        // Een vakje leegmaken stopt het ook.
        l.advance(&mut s, 0.1);
        let o = l.clear(&mut s, 1, 1, Some(3.0));
        assert_eq!(o, [Order::Launch { lane: 1, at: 3.0, slot: None }]);
        assert!(s.lanes[1].slot(1).is_none() && l.changed);
    }
}
