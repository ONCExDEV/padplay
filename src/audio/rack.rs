//! De speler achter de Looper en Samples: meerdere sporen met stukjes geluid, allemaal op één klok.
//!
//! Wat er klinkt volgt helemaal uit de plek op de tijdlijn: een stukje leest altijd het frame dat bij
//! die plek hoort. Daardoor lopen sporen nooit uit elkaar, hoor je een aanpassing meteen zonder dat
//! iets opnieuw begint, en klinkt een export precies zoals wat je hoorde.
//!
//! De interface stuurt een kant-en-klare [`Score`]; de audiothread rekent alleen nog.

use super::SongBuffer;
use super::fx::{Bus, Delay, MasterParams, Reverb, TrackFx};
use std::sync::Arc;

pub const MAX_LANES: usize = 32;
/// Korte fade tegen tikken (frames bij 48 kHz: 3 ms).
const DECLICK: f32 = 0.003;
/// Zoveel frames tegelijk uitzoeken welke stukjes klinken.
const BLOCK: u64 = 64;

/// Een stukje geluid op de tijdlijn.
#[derive(Clone, Debug)]
pub struct Piece {
    pub buf: SongBuffer,
    /// Eerste frame op de tijdlijn en lengte.
    pub start: u64,
    pub len: u64,
    /// Waar in de buffer het begint (mag negatief zijn: dan eerst stilte).
    pub from: i64,
    /// Elke zoveel frames opnieuw (0 = één keer). Wat in de buffer na `period` komt is uitklank en
    /// klinkt door in de volgende herhaling.
    pub period: u64,
    pub fade_in: u64,
    pub fade_out: u64,
    pub gain: f32,
}

impl Piece {
    #[inline]
    fn raw(&self, i: i64) -> (f32, f32) {
        if i < 0 {
            return (0.0, 0.0);
        }
        match self.buf.get(i as usize * 2..i as usize * 2 + 2) {
            Some(s) => (s[0], s[1]),
            None => (0.0, 0.0),
        }
    }

    /// Geluid `t` frames na het begin van het stukje.
    #[inline]
    fn read(&self, t: u64, edge: u64) -> (f32, f32) {
        let i = self.from + t as i64;
        let (mut l, mut r);
        if self.period > 0 {
            let p = self.period as i64;
            let k = i.rem_euclid(p);
            (l, r) = self.raw(k);
            // De uitklank van de vorige ronde(s), behalve de allereerste keer.
            let mut back = k + p;
            let mut round = i.div_euclid(p);
            while round > 0 && (back as usize) * 2 < self.buf.len() {
                let (a, b) = self.raw(back);
                l += a;
                r += b;
                back += p;
                round -= 1;
            }
        } else {
            (l, r) = self.raw(i);
        }
        let left = self.len - t;
        let (fi, fo) = (self.fade_in.max(edge), self.fade_out.max(edge));
        let mut g = self.gain;
        if t < fi {
            g *= t as f32 / fi as f32;
        }
        if left < fo {
            g *= left as f32 / fo as f32;
        }
        (l * g, r * g)
    }
}

/// Eén spoor: stukjes op de tijdlijn, en loops die je los kunt starten.
#[derive(Clone, Debug, Default)]
pub struct LaneScore {
    pub gain: f32,
    pub fx: TrackFx,
    /// Op volgorde van `start`.
    pub pieces: Vec<Piece>,
    pub slots: Vec<Option<Piece>>,
}

/// Alles wat de audiothread moet weten.
#[derive(Clone, Debug, Default)]
pub struct Score {
    pub lanes: Vec<LaneScore>,
    /// Dit stuk van de tijdlijn herhalen.
    pub region: Option<(u64, u64)>,
    /// De stukjes op de tijdlijn laten horen (uit tijdens het loopen).
    pub arrangement: bool,
    /// Stoppen op dit frame (0 = doorgaan).
    pub end: u64,
    /// Metronoom: (frames per tel, tellen per maat).
    pub click: Option<(f64, u32)>,
    pub echo: MasterParams,
}

/// Een loop die klinkt: welk vakje en op welk frame zijn begin ligt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub slot: u8,
    pub origin: u64,
}

struct Lane {
    bus: Bus,
    gain: f32,
    now: Option<Launch>,
    /// De loop die net gestopt is, met wat er van zijn fade over is.
    old: Option<(Launch, u32)>,
    next: Option<(u64, Option<Launch>)>,
    /// Stukjes die in dit blokje kunnen klinken.
    active: Vec<u32>,
}

/// De speler zelf (draait op de audiothread, of offline voor een export).
pub struct Rack {
    rate: u32,
    score: Arc<Score>,
    lanes: Vec<Lane>,
    playing: bool,
    pos: u64,
    /// 0..1: glijdt bij starten en stoppen, tegen tikken.
    gate: f32,
    /// Waarheen na het uitfaden (bij springen terwijl het speelt).
    jump: Option<u64>,
    checked: u64,
    delay: Delay,
    reverb: Reverb,
    sends: bool,
    click: SongBuffer,
    tick: Option<(u64, usize)>,
    edge: u64,
}

impl Rack {
    pub fn new(rate: u32, click: SongBuffer) -> Self {
        let lanes = (0..MAX_LANES).map(|_| Lane { bus: Bus::default(), gain: f32::NAN, now: None, old: None, next: None, active: Vec::with_capacity(16) }).collect();
        Self {
            rate,
            score: Arc::new(Score::default()),
            lanes,
            playing: false,
            pos: 0,
            gate: 0.0,
            jump: None,
            checked: u64::MAX,
            delay: Delay::new(rate),
            reverb: Reverb::new(rate),
            sends: false,
            click,
            tick: None,
            edge: ((rate as f32 * DECLICK) as u64).max(1),
        }
    }

    /// Nieuwe inhoud; geeft de oude terug, zodat die niet op de audiothread wordt opgeruimd.
    pub fn set_score(&mut self, score: Arc<Score>) -> Arc<Score> {
        for (lane, s) in self.lanes.iter_mut().zip(&score.lanes) {
            if lane.bus.fx != s.fx {
                lane.bus.set(s.fx, self.rate);
            }
        }
        for lane in self.lanes.iter_mut().skip(score.lanes.len()) {
            (lane.now, lane.old, lane.next, lane.gain) = (None, None, None, f32::NAN);
        }
        self.delay.set(score.echo.delay_secs, score.echo.feedback);
        self.reverb.set_room(score.echo.room);
        let sends = score.lanes.iter().any(|l| l.fx.delay > 0.0 || l.fx.reverb > 0.0);
        if sends && !self.sends {
            self.delay.clear();
            self.reverb.clear();
        }
        self.sends = sends;
        self.checked = u64::MAX;
        std::mem::replace(&mut self.score, score)
    }

    pub fn play(&mut self, from: u64) {
        if self.playing && self.gate > 0.0 {
            self.jump = Some(from);
        } else {
            self.seek(from);
        }
        self.playing = true;
    }

    /// Stoppen: de loops zijn daarna ook stil.
    pub fn stop(&mut self) {
        self.playing = false;
        self.jump = None;
    }

    fn seek(&mut self, to: u64) {
        self.pos = to;
        self.checked = u64::MAX;
        self.tick = None;
        self.jump = None;
    }

    /// Op frame `at` een loop starten (`None` = het spoor stil).
    pub fn launch(&mut self, lane: usize, at: u64, what: Option<Launch>) {
        if let Some(l) = self.lanes.get_mut(lane) {
            l.next = Some((at, what));
        }
    }

    /// Echo, galm en filters leeg (na een onbruikbare waarde).
    pub fn flush_effects(&mut self) {
        self.delay.clear();
        self.reverb.clear();
        for l in &mut self.lanes {
            l.bus.clear();
        }
    }

    /// Alle loops vergeten (andere sessie).
    pub fn clear_loops(&mut self) {
        for l in &mut self.lanes {
            (l.now, l.old, l.next) = (None, None, None);
        }
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn pos(&self) -> u64 {
        self.pos
    }

    /// Niets te doen (stil en uitgeklonken)?
    pub fn idle(&self) -> bool {
        !self.playing && self.gate <= 0.0 && !self.sends
    }

    /// Eén stereoframe.
    #[inline]
    pub fn next_frame(&mut self) -> (f32, f32) {
        // Fade van starten, stoppen en springen.
        let step = 1.0 / self.edge as f32;
        if self.playing && self.jump.is_none() {
            self.gate = (self.gate + step).min(1.0);
        } else {
            self.gate = (self.gate - step).max(0.0);
            if self.gate <= 0.0
                && let Some(to) = self.jump
            {
                self.seek(to);
            }
        }
        let mut out = (0.0f32, 0.0f32);
        let (mut dl, mut dr, mut rl, mut rr) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let run = self.gate > 0.0;
        let pos = self.pos;
        if run && (pos / BLOCK != self.checked) {
            self.look_ahead(pos);
        }
        let score = &*self.score;
        for (lane, s) in self.lanes.iter_mut().zip(&score.lanes) {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            if run {
                if let Some((at, what)) = lane.next
                    && pos >= at
                {
                    if let Some(old) = lane.now
                        && what != Some(old)
                    {
                        lane.old = Some((old, self.edge as u32));
                    }
                    lane.now = what;
                    lane.next = None;
                }
                if score.arrangement {
                    for i in &lane.active {
                        let p = &s.pieces[*i as usize];
                        if pos >= p.start && pos < p.start + p.len {
                            let (a, b) = p.read(pos - p.start, self.edge);
                            l += a;
                            r += b;
                        }
                    }
                }
                if let Some(x) = lane.now
                    && pos >= x.origin
                    && let Some(Some(p)) = s.slots.get(x.slot as usize)
                {
                    let (a, b) = p.read(pos - x.origin, self.edge);
                    l += a;
                    r += b;
                }
                if let Some((x, left)) = &mut lane.old {
                    let g = *left as f32 / self.edge as f32;
                    if pos >= x.origin
                        && let Some(Some(p)) = s.slots.get(x.slot as usize)
                    {
                        let (a, b) = p.read(pos - x.origin, self.edge);
                        l += a * g;
                        r += b * g;
                    }
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        lane.old = None;
                    }
                }
            }
            // Volume glijdt, zodat dempen en schuiven niet tikt.
            if lane.gain.is_nan() {
                lane.gain = s.gain;
            } else if lane.gain != s.gain {
                let d = s.gain - lane.gain;
                lane.gain = if d.abs() < 1e-4 { s.gain } else { lane.gain + d * (150.0 / self.rate as f32) };
            }
            let g = lane.gain * self.gate;
            l *= g;
            r *= g;
            if lane.bus.active() {
                (l, r) = lane.bus.process(l, r);
            }
            out.0 += l;
            out.1 += r;
            if s.fx.delay > 0.0 {
                dl += l * s.fx.delay;
                dr += r * s.fx.delay;
            }
            if s.fx.reverb > 0.0 {
                rl += l * s.fx.reverb;
                rr += r * s.fx.reverb;
            }
        }
        if self.sends {
            let (a, b) = self.delay.process(dl, dr);
            let (c, d) = self.reverb.process(rl + a * 0.3, rr + b * 0.3);
            out.0 += a + c;
            out.1 += b + d;
        }
        if run {
            self.metronome(&mut out);
        }
        if run && self.playing {
            self.pos += 1;
            if let Some((a, b)) = self.score.region
                && self.score.arrangement
                && b > a
                && self.pos == b
            {
                self.pos = a;
                self.checked = u64::MAX;
            } else if self.score.end > 0 && self.pos >= self.score.end && self.score.arrangement {
                self.stop();
            }
        }
        out
    }

    /// Welke stukjes klinken er ergens in dit blokje?
    fn look_ahead(&mut self, pos: u64) {
        self.checked = pos / BLOCK;
        let (from, to) = (self.checked * BLOCK, (self.checked + 1) * BLOCK);
        for (lane, s) in self.lanes.iter_mut().zip(&self.score.lanes) {
            lane.active.clear();
            for (i, p) in s.pieces.iter().enumerate() {
                if p.start >= to {
                    break;
                }
                if p.start + p.len > from && lane.active.len() < lane.active.capacity() {
                    lane.active.push(i as u32);
                }
            }
        }
    }

    fn metronome(&mut self, out: &mut (f32, f32)) {
        let Some((beat, bar)) = self.score.click else {
            self.tick = None;
            return;
        };
        if beat < 1.0 {
            return;
        }
        let k = (self.pos as f64 / beat).floor();
        if (k * beat).round() as u64 == self.pos && self.playing {
            self.tick = Some((k as u64, 0));
        }
        let half = self.click.len() / 4;
        if let Some((k, i)) = &mut self.tick {
            let base = if *k % u64::from(bar.max(1)) == 0 { 0 } else { half };
            if *i < half {
                out.0 += self.click[(base + *i) * 2] * 0.5;
                out.1 += self.click[(base + *i) * 2 + 1] * 0.5;
                *i += 1;
            }
        }
    }

    /// De tijdlijn offline mengen: frames `from..to`, plus hooguit `tail` frames uitklank.
    pub fn render(rate: u32, score: Arc<Score>, from: u64, to: u64, tail: u64, mut progress: impl FnMut(f32) -> bool) -> Option<Vec<f32>> {
        let mut rack = Rack::new(rate, super::engine::click_buffer(rate));
        rack.set_score(score);
        rack.play(from);
        let total = (to.saturating_sub(from) + tail) as usize;
        let mut out = Vec::with_capacity(total * 2);
        for i in 0..total {
            let (l, r) = rack.next_frame();
            out.extend([l, r]);
            if i % 65_536 == 0 && !progress(i as f32 / total.max(1) as f32) {
                return None;
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> SongBuffer {
        Arc::new((0..n).flat_map(|i| [i as f32, i as f32]).collect())
    }

    fn piece(buf: SongBuffer, start: u64, len: u64) -> Piece {
        Piece { buf, start, len, from: 0, period: 0, fade_in: 0, fade_out: 0, gain: 1.0 }
    }

    fn rack(score: Score) -> Rack {
        let mut r = Rack::new(1000, Arc::new(vec![0.0; 400]));
        r.set_score(Arc::new(score));
        r
    }

    fn lane(pieces: Vec<Piece>, slots: Vec<Option<Piece>>) -> LaneScore {
        LaneScore { gain: 1.0, pieces, slots, ..Default::default() }
    }

    fn run(r: &mut Rack, n: usize) -> Vec<f32> {
        (0..n).map(|_| r.next_frame().0).collect()
    }

    #[test]
    fn lanes_stay_on_the_same_frame() {
        let mut r = rack(Score { arrangement: true, lanes: vec![lane(vec![piece(ramp(500), 100, 300)], vec![]), lane(vec![piece(ramp(500), 100, 300)], vec![])], ..Default::default() });
        r.play(0);
        let out = run(&mut r, 600);
        assert_eq!(out[50], 0.0);
        // Frame 200 op de tijdlijn = frame 100 in de buffer, op beide sporen precies gelijk.
        assert_eq!(out[200], 200.0);
        assert_eq!(out[450], 0.0, "na het einde stil");
        // Midden erin beginnen geeft hetzelfde als doorlopen.
        let mut s = rack((*r.score).clone());
        s.play(200);
        assert_eq!(run(&mut s, 50)[30], out[230]);
    }

    #[test]
    fn a_loop_starts_on_the_bar_and_keeps_time() {
        let p = Piece { period: 200, len: u64::MAX / 4, ..piece(ramp(200), 0, 0) };
        let mut r = rack(Score { lanes: vec![lane(vec![], vec![Some(p)])], ..Default::default() });
        r.play(0);
        r.launch(0, 400, Some(Launch { slot: 0, origin: 400 }));
        let out = run(&mut r, 1300);
        assert!(out[..400].iter().all(|x| *x == 0.0), "wacht op de maat");
        assert_eq!((out[450], out[650], out[1050]), (50.0, 50.0, 50.0), "elke ronde dezelfde plek");
        r.launch(0, 1400, None);
        let out = run(&mut r, 300);
        assert_eq!(out[50], 150.0);
        assert_eq!(out[150], 0.0, "stopt op de maat");
    }

    #[test]
    fn the_tail_rings_into_the_next_round() {
        // Buffer van 300 frames met een herhaling van 200: de laatste 100 klinken over het begin heen.
        let buf: SongBuffer = Arc::new((0..300).flat_map(|i| [if i < 200 { 1.0 } else { 0.5 }; 2]).collect());
        let p = Piece { period: 200, len: 1_000_000, ..piece(buf, 0, 0) };
        let mut r = rack(Score { lanes: vec![lane(vec![], vec![Some(p)])], ..Default::default() });
        r.launch(0, 0, Some(Launch { slot: 0, origin: 0 }));
        r.play(0);
        let out = run(&mut r, 500);
        assert_eq!(out[50], 1.0, "eerste ronde nog zonder uitklank");
        assert_eq!(out[250], 1.5);
        assert_eq!(out[350], 1.0);
    }

    #[test]
    fn region_repeats_and_the_end_stops() {
        let s = Score { arrangement: true, region: Some((100, 200)), lanes: vec![lane(vec![piece(ramp(500), 0, 500)], vec![])], ..Default::default() };
        let mut r = rack(s.clone());
        r.play(100);
        let out = run(&mut r, 350);
        assert_eq!((out[50], out[150], out[250]), (150.0, 150.0, 150.0));
        let mut r = rack(Score { region: None, end: 300, ..s });
        r.play(0);
        run(&mut r, 400);
        assert!(!r.playing() && r.pos() == 300 && r.idle());
    }

    #[test]
    fn jumping_while_playing_does_not_click() {
        let dc: SongBuffer = Arc::new(vec![0.5; 4000]);
        let mut r = rack(Score { arrangement: true, lanes: vec![lane(vec![piece(dc, 0, 2000)], vec![])], ..Default::default() });
        r.play(0);
        run(&mut r, 500);
        r.play(1000);
        let out = run(&mut r, 100);
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.2), "geen sprong in het geluid");
        assert!(r.pos() > 1000);
        r.stop();
        let out = run(&mut r, 20);
        assert_eq!(out[19], 0.0);
    }
}
