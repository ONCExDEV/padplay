//! Patroonmotor: honderden bewegingen die elk uit één getal (`Code`) komen. Een patroon wordt één
//! keer uitgerekend als filmpje van `FRAMES` beeldjes (helderheid + plek in het kleurenpalet per
//! lampje) en daarna alleen nog afgespeeld.
//!
//! Let op: de codes staan in covers en favorieten op schijf. Een bestaand soortnummer of de
//! betekenis van zijn bits nooit veranderen; nieuwe soorten krijgen een nieuw nummer.
//!
//! Dit bestand gebruikt alleen de standaardbibliotheek, zodat `tools/presets` het ook los kan bouwen.

use super::sprites::{self, SPRITES};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Beeldjes per filmpje.
pub const FRAMES: usize = 48;
/// Het veld loopt één lampje buiten de 8×8 door, voor licht dat over de rand gaat.
const W: usize = 10;
const CELLS: usize = W * W;

/// Eerste nummer van elke familie.
const MOVERS: u8 = 64;
const LINES: u8 = 92;
const FLOWS: u8 = 112;
const PICTURES: u8 = 160;
const SIMS: u8 = 224;

/// Wat een patroon doet, uitgepakt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Code {
    pub kind: u8,
    /// 0..16: eigen instelling van de soort (armen, zaad, …).
    pub a: u8,
    pub b: u8,
    /// 0..16: staart of dikte.
    pub c: u8,
    /// 0..16: hoe het beweegt.
    pub motion: u8,
    /// 0..8: spiegelen.
    pub sym: u8,
    /// 0..8: waar de kleur van afhangt.
    pub map: u8,
    /// 0 = de pad, 1 = de overkant, 2 = het midden, 3 = de dichtste hoek.
    pub place: u8,
}

impl Code {
    /// Alleen nodig bij het kiezen (`tools/presets`) en in de tests.
    #[allow(dead_code)]
    pub fn pack(self) -> u32 {
        u32::from(self.kind)
            | u32::from(self.a & 15) << 8
            | u32::from(self.b & 15) << 12
            | u32::from(self.c & 15) << 16
            | u32::from(self.motion & 15) << 20
            | u32::from(self.sym & 7) << 24
            | u32::from(self.map & 7) << 27
            | u32::from(self.place & 3) << 30
    }

    pub fn unpack(v: u32) -> Self {
        let n = |shift: u32, mask: u32| (v >> shift & mask) as u8;
        Self { kind: n(0, 255), a: n(8, 15), b: n(12, 15), c: n(16, 15), motion: n(20, 15), sym: n(24, 7), map: n(27, 7), place: n(30, 3) }
    }

    pub fn family(self) -> Family {
        match self.kind {
            0..MOVERS => Family::Order,
            MOVERS..LINES => Family::Movers,
            LINES..FLOWS => Family::Lines,
            FLOWS..PICTURES => Family::Flow,
            PICTURES..SIMS => Family::Picture,
            _ => Family::Sim,
        }
    }

    /// Eén keer het patroon op normale snelheid (s).
    pub fn seconds(self) -> f64 {
        match self.family() {
            Family::Order => match self.motion {
                0 | 2 | 5 => 0.9,
                1 | 3 => 1.0,
                8 | 15 => 1.6,
                7 | 13 => 1.5,
                _ => 1.2,
            },
            Family::Movers => 1.8,
            Family::Lines => 1.6,
            Family::Flow => 2.4,
            Family::Picture => 1.6,
            Family::Sim => 2.8,
        }
    }

    /// Loopt dit patroon naadloos rond (dan blijft het bij een lang licht gewoon doorgaan)?
    pub fn loops(self) -> bool {
        self.family() == Family::Flow
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// Een volgorde over de lampjes, met een beweging erdoorheen.
    Order,
    /// Lopende punten met een staart.
    Movers,
    /// Draaiende en schuivende lijnen.
    Lines,
    /// Doorlopende velden: water, plasma, ritme.
    Flow,
    /// Plaatjes van 8×8.
    Picture,
    /// Kleine simulaties en spelletjes.
    Sim,
}

/// De soorten: (nummer, naam). De plaatjes (160..224) staan in `sprites`, de simulaties in `SIM_NAMES`.
pub const KINDS: [(u8, &str); 136] = [
    (0, "Kring"),
    (1, "Vierkant"),
    (2, "Wieber"),
    (3, "Ovaal"),
    (4, "Waaier"),
    (5, "Spiraal"),
    (6, "Roos"),
    (7, "Ster"),
    (8, "Vonkster"),
    (9, "Vlinderdas"),
    (10, "Kruispunt"),
    (11, "X-kruis"),
    (12, "Schuine veeg"),
    (13, "Dubbele veeg"),
    (14, "Pijlpunt"),
    (15, "Zaagtand"),
    (16, "Golffront"),
    (17, "Trap"),
    (18, "Slalom"),
    (19, "Lift"),
    (20, "Slakkenhuis"),
    (21, "Schuine slinger"),
    (22, "Doolhofpad"),
    (23, "Z-sprong"),
    (24, "Paardensprong"),
    (25, "Weefsel"),
    (26, "Driehoekjes"),
    (27, "Kubus"),
    (28, "Om en om"),
    (29, "Losse pads"),
    (30, "Vlekken"),
    (31, "Dambordkring"),
    (32, "Vijfsprong"),
    (33, "Blokken"),
    (34, "Ritsrijen"),
    (35, "Ritskolommen"),
    (36, "Kam"),
    (37, "Vier vakken"),
    (38, "Vier kringen"),
    (39, "Molentjes"),
    (40, "Doolhof"),
    (41, "Bliksempad"),
    (42, "Druppels"),
    (43, "Scherven"),
    (44, "Twee bronnen"),
    (45, "Regenbuien"),
    (46, "Zijwind"),
    (47, "Driehoek"),
    (48, "Veelhoek"),
    (49, "Hartgolf"),
    (50, "Zandloper"),
    (51, "Lijstjes"),
    (52, "Renbaan"),
    (53, "Tandwielen"),
    (54, "Domino"),
    (55, "Tovervierkant"),
    (56, "Rekenraster"),
    (57, "Boog"),
    (58, "Zadel"),
    (59, "Hoekwaaier"),
    (60, "Dubbele spiraal"),
    (61, "Skyline"),
    (62, "Slinger"),
    (63, "Bultjes"),
    (64, "Lussen"),
    (65, "Planeten"),
    (66, "Samenkomst"),
    (67, "Draaiende knal"),
    (68, "Fontein"),
    (69, "Stuiterballen"),
    (70, "Biljart"),
    (71, "Achtbaan"),
    (72, "Kruiper"),
    (73, "DNA"),
    (74, "Slingerrij"),
    (75, "Spirograaf"),
    (76, "Tegenlopers"),
    (77, "Dwaallicht"),
    (78, "Springpaard"),
    (79, "Plons"),
    (80, "Sterrenregen"),
    (81, "Vuurpijlen"),
    (82, "Zwerm"),
    (83, "Treinen"),
    (84, "Liften"),
    (85, "Zigzagstraal"),
    (86, "Draaikolk"),
    (87, "Pong"),
    (88, "Bijen"),
    (89, "Bocht naar de pad"),
    (90, "Touwtje"),
    (91, "Wissel"),
    (92, "Rotorblad"),
    (93, "Draaiend vierkant"),
    (94, "Draaiende driehoek"),
    (95, "Schaar"),
    (96, "Laserwaaier"),
    (97, "Stuiterlijn"),
    (98, "Web"),
    (99, "Groeiende veelhoek"),
    (100, "Klokwijzers"),
    (101, "Ruitenwisser"),
    (102, "Laserhek"),
    (112, "Plasmaveld"),
    (113, "Moiré"),
    (114, "Draaiend dambord"),
    (115, "Draaiende strepen"),
    (116, "Caleidoscoop"),
    (117, "Vierkante tunnel"),
    (118, "Dartbord"),
    (119, "Kolk"),
    (120, "Bubbels"),
    (121, "Trilplaat"),
    (122, "Stippenraster"),
    (123, "Wisselbord"),
    (124, "Vlechtwerk"),
    (125, "Vuurzee"),
    (126, "Waterlijn"),
    (127, "Geluidsbalken"),
    (128, "Middenbalken"),
    (129, "Noorderlicht"),
    (130, "Regenplassen"),
    (131, "Onweer"),
    (132, "Storing"),
    (133, "Radarblips"),
    (134, "Hartklop"),
    (135, "Wolken"),
    (136, "Lavalamp"),
    (137, "Lint"),
    (138, "Jaloezie"),
    (139, "Windmolenveld"),
    (140, "Lopende band"),
    (141, "Streepjescode"),
    (142, "Beatblokken"),
    (143, "Stappenteller"),
    (144, "Dansvloer"),
];

/// De simulaties: nummer 224 en verder.
pub const SIM_NAMES: [&str; 14] =
    ["Levende cellen", "Kleurstrijd", "Vallende blokken", "Zandbak", "Slangenspel", "Ruimteschip", "Kristal", "Mier", "Celregels", "Bosbrand", "Sorteren", "Rimpelbad", "Veroveren", "Lichtknoppen"];

/// Hoeveel verschillende soorten beweging er zijn.
#[allow(dead_code)] // Voor `tools/presets`.
pub fn all_kinds() -> impl Iterator<Item = u8> {
    KINDS.iter().map(|k| k.0).chain((0..SPRITES.len() as u8).map(|i| PICTURES + i)).chain((0..SIM_NAMES.len() as u8).map(|i| SIMS + i))
}

pub fn kind_name(kind: u8) -> &'static str {
    match kind {
        PICTURES..SIMS => sprites::SPRITES.get(usize::from(kind - PICTURES)).map_or("Plaatje", |s| s.0),
        SIMS.. => SIM_NAMES.get(usize::from(kind - SIMS)).copied().unwrap_or("Simulatie"),
        _ => KINDS.iter().find(|k| k.0 == kind).map_or("Patroon", |k| k.1),
    }
}

/// Een uitgerekend patroon: per beeldje en lampje (helderheid, plek in het palet).
#[derive(Debug)]
pub struct Movie {
    cells: Vec<[u8; 2]>,
    looped: bool,
}

impl Movie {
    /// Helderheid en kleurplek (beide 0..1) op (kolom, rij) bij punt `t` (0..1) van het filmpje.
    pub fn at(&self, col: f32, row: f32, t: f32) -> (f32, f32) {
        let (c, r) = (col.round() + 1.0, row.round() + 1.0);
        if !(0.0..W as f32).contains(&c) || !(0.0..W as f32).contains(&r) {
            return (0.0, 0.0);
        }
        let i = r as usize * W + c as usize;
        let (f, g, k) = if self.looped {
            let x = t.rem_euclid(1.0) * FRAMES as f32;
            let f = (x as usize).min(FRAMES - 1);
            (f, (f + 1) % FRAMES, x - f as f32)
        } else {
            let x = t.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
            let f = (x as usize).min(FRAMES - 1);
            (f, (f + 1).min(FRAMES - 1), x - f as f32)
        };
        let (p, q) = (self.cells[f * CELLS + i], self.cells[g * CELLS + i]);
        let v = f32::from(p[0]) * (1.0 - k) + f32::from(q[0]) * k;
        let u = if f32::from(p[0]) * (1.0 - k) >= f32::from(q[0]) * k { p[1] } else { q[1] };
        (v / 255.0, f32::from(u) / 255.0)
    }
}

/// Code en pad (rij × 8 + kolom).
type Key = (u32, u8);

/// De laatst gebruikte filmpjes, ongeveer 10 kB per stuk. Is `new` vol, dan wordt hij `old`; wat
/// daarna niet meer gevraagd wordt, verdwijnt bij de volgende wissel.
#[derive(Default)]
struct Cache {
    new: HashMap<Key, Arc<Movie>>,
    old: HashMap<Key, Arc<Movie>>,
}

impl Cache {
    const KEEP: usize = 800;

    fn get(&mut self, key: Key) -> Option<Arc<Movie>> {
        if let Some(m) = self.new.get(&key) {
            return Some(m.clone());
        }
        let m = self.old.remove(&key)?;
        self.put(key, m.clone());
        Some(m)
    }

    fn put(&mut self, key: Key, m: Arc<Movie>) {
        if self.new.len() >= Self::KEEP {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(key, m);
    }
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn key(code: u32, origin: (f32, f32)) -> Key {
    (code, pad_index(origin.0, origin.1) as u8)
}

fn lookup(key: Key) -> Option<Arc<Movie>> {
    cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(key)
}

fn make(key: Key) -> Arc<Movie> {
    let m = Arc::new(bake(Code::unpack(key.0), (f32::from(key.1 % 8), f32::from(key.1 / 8))));
    cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(key, m.clone());
    m
}

/// Het filmpje bij een code, gestart vanaf pad `origin` (kolom, rij).
pub fn movie(code: u32, origin: (f32, f32)) -> Arc<Movie> {
    let key = key(code, origin);
    lookup(key).unwrap_or_else(|| make(key))
}

/// Voor de presetlijst: ligt het filmpje klaar? Zo niet, dan wordt het op de achtergrond gemaakt,
/// zodat snel bladeren door duizenden presets nooit hapert.
pub fn ready(code: u32, origin: (f32, f32)) -> bool {
    /// Wat het laatst gevraagd is, is nu in beeld en gaat voor; de rest is al voorbij gescrold.
    const WAITING: usize = 120;
    static QUEUE: OnceLock<(Mutex<Vec<Key>>, Condvar)> = OnceLock::new();
    let key = key(code, origin);
    if lookup(key).is_some() {
        return true;
    }
    let (queue, wake) = QUEUE.get_or_init(|| {
        for _ in 0..2 {
            std::thread::spawn(|| {
                let (queue, wake) = QUEUE.wait();
                loop {
                    let mut q = queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    while q.is_empty() {
                        q = wake.wait(q).unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    let next = q.pop();
                    drop(q);
                    if let Some(k) = next.filter(|k| lookup(*k).is_none()) {
                        make(k);
                    }
                }
            });
        }
        Default::default()
    });
    let mut q = queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !q.contains(&key) {
        if q.len() >= WAITING {
            q.remove(0);
        }
        q.push(key);
        wake.notify_one();
    }
    false
}

// ---------------------------------------------------------------------------
// Hulpjes
// ---------------------------------------------------------------------------

/// Vaste willekeur 0..1 uit drie getallen.
fn hash(seed: u32, a: i32, b: i32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ (a as u32).wrapping_mul(0x85EB_CA77) ^ (b as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

fn gauss(x: f32, w: f32) -> f32 {
    (-(x * x) / (w * w)).exp()
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Zachte ruis 0..1.
fn noise(seed: u32, x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(x - ix), smooth(y - iy));
    let h = |i: i32, j: i32| hash(seed, ix as i32 + i, iy as i32 + j);
    let top = h(0, 0) + (h(1, 0) - h(0, 0)) * fx;
    let low = h(0, 1) + (h(1, 1) - h(0, 1)) * fx;
    top + (low - top) * fy
}

/// Heen en weer: 0 → 1 → 0 voor x van 0 tot 1.
fn tri(x: f32) -> f32 {
    1.0 - (2.0 * x.rem_euclid(1.0) - 1.0).abs()
}

/// Een lopende plek terugkaatsen binnen 0..7.
fn bounce(x: f32) -> f32 {
    let m = x.rem_euclid(14.0);
    if m > 7.0 { 14.0 - m } else { m }
}

fn cell_pos(i: usize) -> (f32, f32) {
    ((i % W) as f32 - 1.0, (i / W) as f32 - 1.0)
}

fn inside(i: usize) -> bool {
    let (x, y) = (i % W, i / W);
    (1..=8).contains(&x) && (1..=8).contains(&y)
}

/// Lampje van de 8×8 (0..64) bij een plek; buiten de 8×8 het dichtste.
fn pad_index(x: f32, y: f32) -> usize {
    y.round().clamp(0.0, 7.0) as usize * 8 + x.round().clamp(0.0, 7.0) as usize
}

/// De gespiegelde plekken van een punt.
fn images(sym: u8, (x, y): (f32, f32)) -> ([(f32, f32); 4], usize) {
    let p = (x, y);
    match sym {
        1 => ([p, (7.0 - x, y), p, p], 2),
        2 => ([p, (x, 7.0 - y), p, p], 2),
        3 => ([p, (7.0 - x, y), (x, 7.0 - y), (7.0 - x, 7.0 - y)], 4),
        4 => ([p, (y, x), p, p], 2),
        5 => ([p, (7.0 - x, 7.0 - y), p, p], 2),
        6 => ([p, (7.0 - y, x), (7.0 - x, 7.0 - y), (y, 7.0 - x)], 4),
        _ => ([p, p, p, p], 1),
    }
}

fn anchor(place: u8, (ox, oy): (f32, f32)) -> (f32, f32) {
    match place {
        1 => (7.0 - ox, 7.0 - oy),
        2 => (3.5, 3.5),
        3 => (if ox < 3.5 { 0.0 } else { 7.0 }, if oy < 3.5 { 0.0 } else { 7.0 }),
        _ => (ox, oy),
    }
}

/// Plek in het palet. `v` = helderheid, `d` = plek in de vorm, `t` = tijd, `id` = welk onderdeel.
fn tint(map: u8, v: f32, d: f32, t: f32, id: f32, (x, y): (f32, f32), (px, py): (f32, f32)) -> f32 {
    match map {
        0 => 1.0 - v,
        1 => d,
        2 => ((y - py).atan2(x - px) / TAU).rem_euclid(1.0),
        3 => t,
        4 => id,
        5 => ((x + y) / 14.0).clamp(0.0, 1.0),
        6 => ((x.round() as i32 + y.round() as i32).rem_euclid(2)) as f32,
        _ => (d + t * 1.5).rem_euclid(1.0),
    }
}

/// Het doek waarop een patroon wordt uitgerekend.
struct Canvas {
    cells: Vec<(f32, f32)>,
}

impl Canvas {
    fn new() -> Self {
        Self { cells: vec![(0.0, 0.0); FRAMES * CELLS] }
    }

    /// Het felste wint.
    fn put(&mut self, f: usize, i: usize, v: f32, u: f32) {
        let c = &mut self.cells[f * CELLS + i];
        if v > c.0 {
            *c = (v, u);
        }
    }

    /// De nagloed van het vorige beeldje.
    fn trail(&mut self, f: usize, keep: f32, drift: f32) {
        if f == 0 {
            return;
        }
        for i in 0..CELLS {
            let (v, u) = self.cells[(f - 1) * CELLS + i];
            self.cells[f * CELLS + i] = (v * keep, (u + drift).min(1.0));
        }
    }

    fn finish(self, looped: bool) -> Movie {
        let top = self.cells.iter().enumerate().filter(|(i, _)| inside(i % CELLS)).map(|(_, c)| c.0).fold(0.0f32, f32::max).max(1e-3);
        let cells = self
            .cells
            .iter()
            .enumerate()
            .map(|(i, &(v, u))| {
                let t = (i / CELLS) as f32 / (FRAMES - 1) as f32;
                // Een gewoon patroon dooft aan het eind uit; een doorlopend veld doet dat bij het afspelen.
                let out = if looped { 1.0 } else { smooth((1.0 - t) / 0.16) };
                let v = (v / top).clamp(0.0, 1.0) * out;
                [(v * 255.0).round() as u8, (u.clamp(0.0, 1.0) * 255.0).round() as u8]
            })
            .collect();
        Movie { cells, looped }
    }
}

fn bake(c: Code, origin: (f32, f32)) -> Movie {
    let at = anchor(c.place, origin);
    match c.family() {
        Family::Order => order(c, at),
        Family::Movers => movers(c, at),
        Family::Lines => lines(c, at),
        Family::Flow => flow(c, at),
        Family::Picture => picture(c, at),
        Family::Sim => sim(c, at),
    }
}

// ---------------------------------------------------------------------------
// Volgordes: elk lampje krijgt een beurt, en er loopt een beweging doorheen
// ---------------------------------------------------------------------------

fn order(c: Code, at: (f32, f32)) -> Movie {
    let table = order_table(c, at);
    let mut raw = [0.0f32; CELLS];
    for (i, r) in raw.iter_mut().enumerate() {
        let (img, n) = images(c.sym, cell_pos(i));
        *r = img[..n].iter().map(|&(x, y)| order_at(c, at, x, y, table.as_ref())).fold(f32::INFINITY, f32::min);
        if c.sym == 7 {
            // Verweven: om en om een lampje later.
            let (x, y) = cell_pos(i);
            if (x as i32 + y as i32).rem_euclid(2) == 1 {
                *r += 1.6;
            }
        }
    }
    let (lo, hi) = raw.iter().enumerate().filter(|(i, _)| inside(*i)).fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), (_, r)| (l.min(*r), h.max(*r)));
    let span = (hi - lo).max(1e-3);
    let mut out = Canvas::new();
    for f in 0..FRAMES {
        let t = f as f32 / (FRAMES - 1) as f32;
        for (i, r) in raw.iter().enumerate() {
            let d = ((r - lo) / span).clamp(0.0, 1.15);
            let (x, y) = cell_pos(i);
            let id = hash(91, x as i32, y as i32);
            let v = drive(c, d, t, id);
            if v > 0.004 {
                out.put(f, i, v, tint(c.map, v, d, t, id, (x, y), at));
            }
        }
    }
    out.finish(false)
}

/// De 16 bewegingen. `d` = beurt van het lampje (0..1), `t` = tijd (0..1).
fn drive(c: Code, d: f32, t: f32, id: f32) -> f32 {
    let k = f32::from(c.c) / 15.0;
    let w = 0.07 + 0.11 * k;
    let tail = 0.12 + 0.6 * k;
    let comet = |h: f32, d: f32| {
        let x = h - d;
        if x < 0.0 { gauss(x, 0.05) * 0.6 } else { (1.0 - x / tail).max(0.0).powf(1.5) }
    };
    match c.motion {
        0 => gauss(d - t * (1.0 + w), w),
        1 => comet(t * (1.0 + tail), d),
        2 => gauss(1.0 - d - t * (1.0 + w), w),
        3 => comet(t * (1.0 + tail), 1.0 - d),
        4 => smooth((t / 0.6 - d) / 0.06 + 0.5) * (1.0 - smooth((t - 0.65) / 0.35)),
        5 => {
            let h = t * (1.2 + tail);
            if d <= h && d > h - 0.15 - tail * 0.8 { 1.0 } else { 0.0 }
        }
        6 => smooth((tri(t) * 1.15 - d) / 0.07 + 0.5),
        7 => {
            let h = tri(t);
            let behind = if t < 0.5 { h - d } else { d - h };
            if behind < 0.0 { gauss(behind, 0.07) } else { (1.0 - behind / tail).max(0.0) }
        }
        8 => {
            let n = 2 + c.c % 3;
            (0..n).map(|k| gauss(d - (t * 1.75 - f32::from(k) * 0.32), 0.08) * (1.0 - 0.2 * f32::from(k))).fold(0.0, f32::max)
        }
        9 => {
            let n = f32::from(3 + c.c % 5);
            let now = (t * n * 1.2).floor();
            let mine = (d * n).floor().min(n - 1.0);
            if mine > now { 0.0 } else { 0.28f32.powf(now - mine) * (1.0 - 0.4 * (t * n * 1.2).fract()) }
        }
        10 => {
            let e = (d - 0.5).abs() * 2.0;
            if t < 0.55 {
                comet(t / 0.55 * (1.0 + tail * 0.3), 1.0 - e)
            } else {
                let h = (t - 0.55) / 0.45;
                gauss(e - h, 0.25) * (1.0 - h)
            }
        }
        11 => {
            let left = d - (t - 0.08) * 1.15;
            let on = smooth(t / 0.05);
            if left > 0.0 { on } else { on * (1.0 + left * 6.0).max(0.0) * if (left * 60.0) as i32 % 2 == 0 { 0.9 } else { 0.3 } }
        }
        12 => {
            let h = (t / 0.7).powi(3) * (1.0 + tail * 0.2);
            if t < 0.7 { comet(h, d).max(gauss(d, 0.1) * 0.5) } else { (1.0 - (t - 0.7) / 0.3) * (0.35 + 0.65 * d) }
        }
        13 => {
            let h = (t * PI * 3.5).cos().abs() * (1.0 - t).powf(0.7);
            smooth((h * 1.1 - d) / 0.08 + 0.5)
        }
        14 => {
            let local = (t - d * 0.55 - id * 0.18) / (0.16 + 0.14 * k);
            if (0.0..1.0).contains(&local) { (local * PI).sin().powf(0.7) } else { 0.0 }
        }
        _ => {
            let bands = 1.5 + f32::from(c.c % 4);
            let w = 0.5 + 0.5 * (TAU * (d * bands - t * 3.0)).cos();
            w * w * w * smooth(t / 0.08) * (1.0 - 0.5 * t)
        }
    }
}

/// Volgordes die vooraf over de hele 8×8 uitgerekend worden.
fn order_table(c: Code, (px, py): (f32, f32)) -> Option<[f32; 64]> {
    let seed = u32::from(c.a) * 16 + u32::from(c.b) + 1000 * u32::from(c.kind);
    let start = pad_index(px, py);
    let mut d = [0.0f32; 64];
    match c.kind {
        20 => {
            // Slakkenhuis: vanaf een hoek in een spiraal naar binnen.
            let (mut x, mut y, mut dx, mut dy) = (0i32, 0i32, 1i32, 0i32);
            let mut seen = [false; 64];
            for k in 0..64 {
                let i = (y * 8 + x) as usize;
                seen[i] = true;
                // a kiest de hoek, b de draairichting.
                let (mut ex, mut ey) = (x, y);
                if c.b & 1 == 1 {
                    (ex, ey) = (ey, ex);
                }
                for _ in 0..c.a % 4 {
                    (ex, ey) = (7 - ey, ex);
                }
                d[(ey * 8 + ex) as usize] = k as f32;
                let free = |x: i32, y: i32, s: &[bool; 64]| (0..8).contains(&x) && (0..8).contains(&y) && !s[(y * 8 + x) as usize];
                if !free(x + dx, y + dy, &seen) {
                    (dx, dy) = (-dy, dx);
                }
                x += dx;
                y += dy;
                if !(0..8).contains(&x) || !(0..8).contains(&y) {
                    break;
                }
            }
        }
        22 => {
            for (i, v) in d.iter_mut().enumerate() {
                let (mut x, mut y, mut n, mut s) = (i as u32 % 8, i as u32 / 8, 0, 4);
                while s > 0 {
                    let (rx, ry) = (u32::from(x & s > 0), u32::from(y & s > 0));
                    n += s * s * ((3 * rx) ^ ry);
                    if ry == 0 {
                        if rx == 1 {
                            x = 7 - x;
                            y = 7 - y;
                        }
                        std::mem::swap(&mut x, &mut y);
                    }
                    s /= 2;
                }
                *v = ((n as i32 + i32::from(c.a) * 4) % 64) as f32;
            }
        }
        24 => {
            let jumps = [(1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1)];
            let far = [(1, 3), (3, 1), (-1, 3), (-3, 1), (1, -3), (3, -1), (-1, -3), (-3, -1)];
            let zebra = [(2, 3), (3, 2), (-2, 3), (-3, 2), (2, -3), (3, -2), (-2, -3), (-3, -2)];
            let steps = [jumps, far, zebra][usize::from(c.a % 3)];
            d = flood(start, |i, j| {
                let (dx, dy) = ((j % 8) as i32 - (i % 8) as i32, (j / 8) as i32 - (i / 8) as i32);
                steps.contains(&(dx, dy))
            });
            for (i, v) in d.iter_mut().enumerate() {
                *v += f32::from(c.b) * 0.05 * hash(seed, i as i32, 0);
            }
        }
        40 => {
            // Doolhof: een willekeurige boom over de pads, en dan de afstand erdoorheen.
            let open = maze(seed);
            d = flood(start, |i, j| open[i].contains(&j));
        }
        41 => {
            // Bliksempad: een grillig pad van de pad naar de rand; de rest volgt op afstand.
            let mut path = vec![(px, py)];
            let dir = TAU * f32::from(c.a) / 16.0;
            let (mut x, mut y) = (px, py);
            for k in 0..10 {
                let bend = (hash(seed, k, 3) - 0.5) * 2.4;
                x += (dir + bend).cos() * 1.2;
                y += (dir + bend).sin() * 1.2;
                path.push((x, y));
            }
            for (i, v) in d.iter_mut().enumerate() {
                let (cx, cy) = ((i % 8) as f32, (i / 8) as f32);
                *v = path.iter().enumerate().map(|(k, p)| k as f32 * 0.5 + (cx - p.0).hypot(cy - p.1) * 3.0).fold(f32::INFINITY, f32::min);
            }
        }
        55 => {
            for (i, v) in d.iter_mut().enumerate() {
                let (x, y) = (i % 8, i / 8);
                let flip = (x % 4 == y % 4) || (x % 4 + y % 4 == 3);
                let n = (y * 8 + x) as i32;
                let n = if flip { 63 - n } else { n };
                *v = ((n * [1, 3, 5, 7][usize::from(c.a % 4)] + i32::from(c.b) * 4) % 64) as f32;
            }
        }
        _ => return None,
    }
    Some(d)
}

/// Afstand in stappen vanaf `start` als je van i naar j mag.
fn flood(start: usize, step: impl Fn(usize, usize) -> bool) -> [f32; 64] {
    let mut d = [f32::INFINITY; 64];
    d[start] = 0.0;
    let mut queue = vec![start];
    let mut k = 0;
    while k < queue.len() {
        let i = queue[k];
        k += 1;
        for j in 0..64 {
            if d[j].is_infinite() && step(i, j) {
                d[j] = d[i] + 1.0;
                queue.push(j);
            }
        }
    }
    let far = d.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max);
    d.map(|v| if v.is_finite() { v } else { far + 1.0 })
}

/// Een willekeurig doolhof zonder rondjes: per pad de pads waar je heen kunt.
fn maze(seed: u32) -> Vec<Vec<usize>> {
    let mut open = vec![Vec::new(); 64];
    let mut seen = [false; 64];
    let mut stack = vec![(hash(seed, 1, 1) * 63.9) as usize];
    seen[stack[0]] = true;
    let mut n = 0;
    while let Some(&i) = stack.last() {
        let (x, y) = ((i % 8) as i32, (i / 8) as i32);
        let free: Vec<usize> = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .map(|(dx, dy)| (x + dx, y + dy))
            .filter(|(x, y)| (0..8).contains(x) && (0..8).contains(y))
            .map(|(x, y)| (y * 8 + x) as usize)
            .filter(|j| !seen[*j])
            .collect();
        n += 1;
        if free.is_empty() {
            stack.pop();
            continue;
        }
        let j = free[(hash(seed, n, 7) * free.len() as f32) as usize % free.len()];
        seen[j] = true;
        open[i].push(j);
        open[j].push(i);
        stack.push(j);
    }
    open
}

/// De beurt van plek (x, y): hoe hoger, hoe later.
fn order_at(c: Code, (px, py): (f32, f32), x: f32, y: f32, table: Option<&[f32; 64]>) -> f32 {
    if let Some(t) = table {
        // Net buiten de 8×8: iets later dan het dichtste lampje.
        let out = (x - x.clamp(0.0, 7.0)).abs() + (y - y.clamp(0.0, 7.0)).abs();
        return t[pad_index(x, y)] + out;
    }
    let (a, b) = (f32::from(c.a), f32::from(c.b));
    let seed = u32::from(c.a) * 16 + u32::from(c.b) + 1000 * u32::from(c.kind);
    let (dx, dy) = (x - px, y - py);
    let (ax, ay) = (dx.abs(), dy.abs());
    let r = dx.hypot(dy);
    let ang = dy.atan2(dx);
    let turn = (ang / TAU).rem_euclid(1.0);
    let (xi, yi) = (x.round().clamp(0.0, 7.0) as i32, y.round().clamp(0.0, 7.0) as i32);
    let (oxi, oyi) = (px.round() as i32, py.round() as i32);
    let polygon = |n: f32, rot: f32| {
        let s = TAU / n;
        let q = (ang + rot).rem_euclid(s) - s / 2.0;
        r * q.cos()
    };
    match c.kind {
        0 => r + 0.15 * b * (ang * (a % 5.0)).sin(),
        1 => ax.max(ay) + 0.25 * b / 15.0 * ax.min(ay),
        2 => ax + ay,
        3 => {
            let th = a * PI / 8.0;
            let (u, v) = (dx * th.cos() + dy * th.sin(), -dx * th.sin() + dy * th.cos());
            u.hypot(v * (1.6 + b * 0.25))
        }
        4 => ((turn + b / 16.0) * (1.0 + a % 5.0)).rem_euclid(1.0) * 8.0 + r * 0.02,
        5 => ((turn * (1.0 + a % 4.0) + r * (0.08 + 0.02 * b)).rem_euclid(1.0)) * 8.0,
        6 => r / (1.15 + 0.85 * (ang * (2.0 + a % 5.0) + b * 0.4).cos()),
        7 => r * (1.0 + 1.1 * (ang * (3.0 + a % 5.0) / 2.0 + b * 0.2).sin().abs()),
        8 => (ax.sqrt() + ay.sqrt()) * (1.0 + 0.04 * a),
        9 => ax * ay + r * 0.05 * a,
        10 => ax.min(ay) * (1.5 + a * 0.3) + ax.max(ay) * 0.3,
        11 => (ax - ay).abs() * (1.5 + a * 0.3) + r * 0.3,
        12 => {
            let th = (a + 0.5) * TAU / 16.0;
            dx * th.cos() + dy * th.sin()
        }
        13 => {
            let th = a * PI / 16.0;
            (dx * th.cos() + dy * th.sin()).abs()
        }
        14 => {
            let s = 0.5 + b * 0.15;
            match c.a % 4 {
                0 => ax * s + dy,
                1 => ax * s - dy,
                2 => ay * s + dx,
                _ => ay * s - dx,
            }
        }
        15 => {
            let z = ((if c.a & 1 == 0 { y } else { x }) + b % 4.0).rem_euclid(4.0);
            let z = if z > 2.0 { 4.0 - z } else { z };
            let s = if c.a & 1 == 0 { x } else { y };
            (if c.a & 2 == 0 { s } else { 7.0 - s }) + z * (0.8 + a * 0.12)
        }
        16 => {
            let (s, q) = if c.a & 1 == 0 { (x, y) } else { (y, x) };
            let s = if c.a & 2 == 0 { s } else { 7.0 - s };
            s + (1.0 + (a / 4.0).floor() * 0.6) * (q * (0.5 + b * 0.09)).sin()
        }
        17 => {
            let n = 2.0 + a % 3.0;
            let (fx, fy) = (if c.b & 1 == 0 { x } else { 7.0 - x }, if c.b & 2 == 0 { y } else { 7.0 - y });
            (fx / n).floor() * 2.0 + (fy / n).floor() * if c.b & 4 == 0 { 2.0 } else { 5.0 } + fx * 0.1
        }
        18 | 19 => {
            let (s, q) = if c.kind == 18 { (x, y) } else { (y, x) };
            let q = if c.a & 1 == 0 { q } else { 7.0 - q };
            let h = 1.0 + (a / 2.0).floor() % 4.0;
            let lane = (q / h).floor();
            let s = if (lane as i32 + i32::from(c.b & 1)).rem_euclid(2) == 0 { s } else { 7.0 - s };
            lane * 8.0 + s
        }
        21 => {
            let (fx, fy) = (if c.a & 1 == 0 { x } else { 7.0 - x }, if c.a & 2 == 0 { y } else { 7.0 - y });
            let k = fx + fy;
            k * 8.0 + if (k as i32).rem_euclid(2) == 0 { fx } else { fy }
        }
        23 => {
            let (x, y) = (xi ^ i32::from(c.a & 7), yi ^ i32::from(c.b & 7));
            (0..3).map(|k| ((x >> k & 1) << (2 * k)) | ((y >> k & 1) << (2 * k + 1))).sum::<i32>() as f32
        }
        25 => ((xi ^ oxi ^ i32::from(c.a & 7)) ^ (yi ^ oyi ^ i32::from(c.b & 7))) as f32 + r * 0.1,
        26 => (((xi ^ i32::from(c.a & 7)) & (yi ^ i32::from(c.b & 7))).count_ones() * 4) as f32 + r * 0.4,
        27 => ((xi ^ oxi).count_ones() * (1 + u32::from(c.a & 1)) + (yi ^ oyi).count_ones() * (1 + u32::from(c.b & 1))) as f32 + hash(seed, xi, yi) * 0.2,
        28 => {
            let rev = [0, 4, 2, 6, 1, 5, 3, 7];
            let (p, q) = (rev[xi as usize], rev[yi as usize]);
            match c.a % 4 {
                0 => p as f32 + q as f32 * 0.1,
                1 => q as f32 + p as f32 * 0.1,
                2 => (p + q) as f32,
                _ => (p * 8 + q) as f32 / 8.0,
            }
        }
        29 => hash(seed, xi, yi) * 8.0 + r * 0.1 * (b % 4.0),
        30 => noise(seed, x * (0.3 + 0.05 * a), y * (0.3 + 0.05 * a)) * 8.0 + r * 0.15,
        31 => {
            let n = 1 + i32::from(c.a % 3);
            let odd = (xi / n + yi / n).rem_euclid(2) as f32;
            odd * (3.0 + b * 0.4) + r * 0.6
        }
        32 => ((xi * [2, 3, 1][usize::from(c.a % 3)] + yi).rem_euclid(3 + i32::from(c.b % 5))) as f32 * 2.0 + r * 0.25,
        33 => {
            let (w, h) = (1 + i32::from(c.a & 3), 1 + i32::from(c.a >> 2));
            let row = yi / h;
            hash(seed, (xi + (row % 2) * (w / 2)) / w, row) * 8.0
        }
        34 => {
            let n = 1 + i32::from(c.a % 4);
            let odd = (yi / n + i32::from(c.b & 1)).rem_euclid(2) == 1;
            (if odd { 7.0 - x } else { x }) + (b / 2.0).floor() * 0.15 * y
        }
        35 => {
            let n = 1 + i32::from(c.a % 4);
            let odd = (xi / n + i32::from(c.b & 1)).rem_euclid(2) == 1;
            (if odd { 7.0 - y } else { y }) + (b / 2.0).floor() * 0.15 * x
        }
        36 => {
            let n = 2 + i32::from(c.a % 3);
            let on = xi.rem_euclid(n) == 0;
            let s = if c.b & 1 == 0 { y } else { 7.0 - y };
            if on { s } else { 9.0 + (xi.rem_euclid(n)) as f32 * 1.5 + (7.0 - s) * 0.5 }
        }
        37 => {
            let q = [[0, 1, 3, 2], [0, 3, 1, 2], [2, 0, 1, 3], [1, 2, 0, 3]][usize::from(c.a % 4)];
            let i = (xi / 4 + (yi / 4) * 2) as usize;
            let (lx, ly) = ((xi % 4) as f32 - 1.5, (yi % 4) as f32 - 1.5);
            let local = match c.b % 4 {
                0 => lx.hypot(ly),
                1 => lx + 1.5,
                2 => ly + 1.5,
                _ => lx.abs() + ly.abs(),
            };
            q[i] as f32 * 4.0 + local
        }
        38 => {
            let n = [4.0, 8.0 / 3.0, 2.7][usize::from(c.a % 3)];
            let (tx, ty) = ((x / n).floor(), (y / n).floor());
            let (lx, ly) = (x - tx * n - (n - 1.0) / 2.0, y - ty * n - (n - 1.0) / 2.0);
            lx.hypot(ly) * 1.5 + hash(seed, tx as i32, ty as i32) * (b * 0.5)
        }
        39 => {
            let spin = [0, 1, 3, 2][(xi % 2 + (yi % 2) * 2) as usize];
            let (tx, ty) = (xi / 2, yi / 2);
            let spin = if c.a & 1 == 1 && (tx + ty) % 2 == 1 { 3 - spin } else { spin };
            spin as f32 * 2.0 + (b * 0.12) * ((tx as f32 * 2.0 - px).hypot(ty as f32 * 2.0 - py))
        }
        42 | 43 => {
            let n = 3 + i32::from(c.a % 4);
            let mut best = (f32::INFINITY, 0);
            for k in 0..n {
                let (sx, sy) = if k == 0 { (px, py) } else { (hash(seed, k, 1) * 7.0, hash(seed, k, 2) * 7.0) };
                let d = (x - sx).hypot(y - sy) + if c.kind == 42 { k as f32 * 0.25 * (b % 4.0) } else { 0.0 };
                if d < best.0 {
                    best = (d, k);
                }
            }
            if c.kind == 42 { best.0 } else { best.1 as f32 * 2.0 + best.0 * 0.25 }
        }
        44 => {
            let (qx, qy) = (7.0 - px, 7.0 - py);
            let (d1, d2) = (r, (x - qx).hypot(y - qy));
            match c.a % 3 {
                0 => d1.min(d2),
                1 => (d1 - d2).abs(),
                _ => d1 + d2,
            }
        }
        45 => (y / 8.0 + hash(seed, xi, 0)).rem_euclid(1.0) * 8.0,
        46 => (x / 8.0 + hash(seed, yi, 0)).rem_euclid(1.0) * 8.0,
        47 => polygon(3.0, a * TAU / 16.0),
        48 => polygon(4.0 + a % 4.0 + 1.0, b * TAU / 32.0),
        49 => {
            let (hx, hy) = (dx / 3.2, -dy / 3.2 + 0.2);
            let q = hx * hx + hy * hy;
            (hx.abs().powf(1.2) + (hy - 0.65 * hx.abs().sqrt()).powi(2)).max(0.0).sqrt() + q * 0.1 * a
        }
        50 => (ax - ay) * if c.a & 1 == 0 { 1.0 } else { -1.0 } + r * 0.05 * b,
        51 => x.min(7.0 - x).min(y).min(7.0 - y) * 3.0 + turn * (b * 0.4),
        52 | 53 => {
            let ring = x.min(7.0 - x).min(y).min(7.0 - y).clamp(0.0, 3.0);
            let th = ((y - 3.5).atan2(x - 3.5) / TAU + a / 16.0).rem_euclid(1.0);
            let flip = c.kind == 53 && (ring as i32) % 2 == 1;
            let th = if flip { 1.0 - th } else { th };
            let arms = 1.0 + b % 4.0;
            ((th * arms + ring * if c.kind == 52 { 0.12 * (b / 4.0).floor() } else { 0.0 }).rem_euclid(1.0)) * 8.0
        }
        54 => {
            let (p, q) = if c.a & 1 == 0 { (xi, yi) } else { (yi, xi) };
            let pair = (p + (q % 2)) / 2;
            hash(seed, pair, q) * 5.0 + (p % 2) as f32 * 0.8
        }
        56 => ((xi + 1) * (yi + 1)).rem_euclid(3 + i32::from(c.a)) as f32 + r * 0.1 * (b % 4.0),
        57 => {
            let k = 0.12 + a * 0.02;
            match c.b % 4 {
                0 => dy + dx * dx * k,
                1 => -dy + dx * dx * k,
                2 => dx + dy * dy * k,
                _ => -dx + dy * dy * k,
            }
        }
        58 => (dx * dx - dy * dy) * if c.a & 1 == 0 { 1.0 } else { -1.0 } + dx * dy * (b - 7.0) * 0.2,
        59 => {
            let (cx, cy) = [(0.0, 0.0), (7.0, 0.0), (7.0, 7.0), (0.0, 7.0)][usize::from(c.a % 4)];
            let th = (y - cy).abs().atan2((x - cx).abs()) / (PI / 2.0);
            let th = if c.a & 4 == 0 { th } else { 1.0 - th };
            (th * (1.0 + b % 3.0)).rem_euclid(1.01) * 8.0
        }
        60 => {
            let k = turn * 2.0 + r * (0.12 + 0.015 * a);
            let arm = (k.floor() as i32).rem_euclid(2);
            let f = k.rem_euclid(1.0);
            (if arm == 0 { f } else { 1.0 - f }) * 8.0
        }
        61 => {
            let h = hash(seed, xi, 0) * (2.0 + b * 0.35);
            if c.a & 1 == 0 { 7.0 - y + h } else { y + h }
        }
        62 => (r - 3.0 - a * 0.2).abs() * 2.0 + ((ang + PI / 2.0).cos() * 0.5 + 0.5) * b * 0.5,
        _ => 4.0 + 2.0 * (x * (0.6 + a * 0.1)).sin() * (y * (0.6 + b * 0.1)).sin() * 2.0,
    }
}

// ---------------------------------------------------------------------------
// Lopende punten met een staart
// ---------------------------------------------------------------------------

/// Een punt: (x, y, sterkte, nummer 0..1).
type Point = (f32, f32, f32, f32);

fn movers(c: Code, at: (f32, f32)) -> Movie {
    let mut out = Canvas::new();
    let keep = [0.0, 0.35, 0.5, 0.6, 0.68, 0.74, 0.79, 0.83, 0.86, 0.885, 0.9, 0.915, 0.93, 0.94, 0.95, 0.955][usize::from(c.c)];
    let wide = if c.motion & 8 == 0 { 0.62 } else { 1.05 };
    let mut pts: Vec<Point> = Vec::new();
    const SUB: usize = 3;
    for f in 0..FRAMES {
        out.trail(f, keep, 0.03);
        for s in 0..SUB {
            let t = (f as f32 + s as f32 / SUB as f32) / FRAMES as f32;
            pts.clear();
            points(c, at, t, &mut pts);
            for &(x, y, v, id) in &pts {
                if v <= 0.0 {
                    continue;
                }
                let (img, n) = images(c.sym, (x, y));
                for &(ix, iy) in &img[..n] {
                    stamp(&mut out, f, (ix, iy), wide, v, |i, v| {
                        let p = cell_pos(i);
                        tint(c.map, v, id, t, id, p, at)
                    });
                }
            }
        }
    }
    out.finish(false)
}

/// Een zachte stip op het doek.
fn stamp(out: &mut Canvas, f: usize, (x, y): (f32, f32), wide: f32, v: f32, tone: impl Fn(usize, f32) -> f32) {
    let reach = (wide * 1.8).ceil() as i32;
    let (cx, cy) = (x.round() as i32, y.round() as i32);
    for gy in (cy - reach).max(-1)..=(cy + reach).min(8) {
        for gx in (cx - reach).max(-1)..=(cx + reach).min(8) {
            let g = gauss((gx as f32 - x).hypot(gy as f32 - y), wide) * v;
            if g > 0.05 {
                let i = ((gy + 1) * W as i32 + gx + 1) as usize;
                out.put(f, i, g, tone(i, g));
            }
        }
    }
}

fn points(c: Code, (px, py): (f32, f32), t: f32, out: &mut Vec<Point>) {
    let (a, b) = (f32::from(c.a), f32::from(c.b));
    let seed = u32::from(c.a) * 16 + u32::from(c.b) + 1000 * u32::from(c.kind);
    let m = c.motion & 7;
    let mf = f32::from(m);
    let n = 1 + usize::from(m % 4);
    let part = |k: usize, n: usize| k as f32 / n as f32;
    let spin = if m & 4 == 0 { 1.0 } else { -1.0 };
    match c.kind {
        64 => {
            for k in 0..n {
                let p = t * TAU + part(k, n) * TAU;
                let (fx, fy) = (1.0 + (a % 4.0), 1.0 + (b % 4.0));
                out.push((3.5 + 3.5 * (p * fx + (a / 4.0).floor() * 0.4).sin(), 3.5 + 3.5 * (p * fy).sin(), 1.0, part(k, n)));
            }
        }
        65 => {
            let n = 2 + usize::from(c.a % 4);
            for k in 0..n {
                let r = 1.0 + k as f32 * (0.9 + 0.1 * (b % 4.0));
                let w = (1.0 + (n - k) as f32 * 0.5) * spin * if c.b & 4 != 0 && k % 2 == 1 { -1.0 } else { 1.0 };
                let p = t * TAU * w + k as f32 * a;
                out.push((px + r * p.cos(), py + r * p.sin(), 1.0, part(k, n)));
            }
            out.push((px, py, 0.8, 0.0));
        }
        66 => {
            let n = 3 + usize::from(c.a % 6);
            let h = smooth(t / 0.6);
            let h = if c.a >= 12 { tri(t) } else { h };
            for k in 0..n {
                let th = part(k, n) * TAU + b * 0.2 + spin * h * mf * 0.5;
                let r = 8.0 * (1.0 - h);
                out.push((px + r * th.cos(), py + r * th.sin(), if t > 0.62 && c.a < 12 { 0.0 } else { 1.0 }, part(k, n)));
            }
            if t > 0.55 && c.a < 12 {
                let r = (t - 0.55) * 9.0;
                for k in 0..12 {
                    let th = part(k, 12) * TAU;
                    out.push((px + r * th.cos(), py + r * th.sin(), 0.8 * (1.0 - t), 1.0));
                }
            }
        }
        67 => {
            let n = 3 + usize::from(c.a % 6);
            for k in 0..n {
                let th = part(k, n) * TAU + b * 0.2 + spin * t * (1.0 + mf % 4.0);
                let r = t.powf(0.7) * 9.0;
                out.push((px + r * th.cos(), py + r * th.sin(), 1.0, part(k, n)));
            }
        }
        68 => {
            let n = 5 + usize::from(c.a % 6);
            for k in 0..n {
                let lt = t * 1.5 - part(k, n) * 0.5;
                if lt < 0.0 {
                    continue;
                }
                let vx = (hash(seed, k as i32, 1) - 0.5) * 11.0;
                let vy = -(8.0 + hash(seed, k as i32, 2) * 7.0);
                let g = 22.0;
                out.push((px + vx * lt, py + vy * lt + 0.5 * g * lt * lt, 1.0, part(k, n)));
            }
        }
        69 => {
            let n = 2 + usize::from(c.a % 5);
            for k in 0..n {
                let x = if n == 1 { px } else { 7.0 * k as f32 / (n - 1) as f32 };
                let p = t * (2.0 + (b % 3.0)) + part(k, n) * mf * 0.3;
                let h = 7.0 * (1.0 - t * 0.6) * (1.0 - (2.0 * p.fract() - 1.0).powi(2));
                let v = (x, 7.0 - h);
                out.push(if m & 4 == 0 { (v.0, v.1, 1.0, part(k, n)) } else { (7.0 - v.1, v.0, 1.0, part(k, n)) });
            }
        }
        70 => {
            for k in 0..n {
                let th = hash(seed, k as i32, 1) * TAU;
                let s = 12.0 + 8.0 * hash(seed, k as i32, 2);
                out.push((bounce(px + th.cos() * s * t), bounce(py + th.sin() * s * t), 1.0, part(k, n)));
            }
        }
        71 => {
            let n = 1 + usize::from(c.a % 4);
            for k in 0..n {
                let p = (t * (1.0 + b % 3.0) * spin + part(k, n)) * TAU;
                let (x, y) = (3.4 * p.sin(), 3.2 * (2.0 * p).sin() * 0.6);
                out.push(if m & 1 == 0 { (3.5 + x, 3.5 + y, 1.0, part(k, n)) } else { (3.5 + y, 3.5 + x, 1.0, part(k, n)) });
            }
        }
        72 => {
            let n = 1 + usize::from(c.a % 4);
            for k in 0..n {
                let s = t * 9.5 - 0.5;
                let q = py + (k as f32 - (n - 1) as f32 / 2.0) * 2.2 + (1.0 + 0.2 * b) * (s * (0.6 + 0.12 * mf) + k as f32).sin();
                let s = if c.b & 1 == 0 { s } else { 7.0 - s };
                out.push(if m & 4 == 0 { (s, q, 1.0, part(k, n)) } else { (q, s, 1.0, part(k, n)) });
            }
        }
        73 => {
            let strands = 2 + usize::from(c.a % 2);
            for row in 0..8 {
                let y = row as f32;
                let grow = smooth((t * 2.2 - y / 8.0) * 4.0) * smooth((2.4 - t * 2.4 + y / 16.0) * 4.0);
                for k in 0..strands {
                    let p = t * TAU * (1.0 + b % 3.0) + y * (0.5 + 0.1 * mf) + part(k, strands) * TAU;
                    let x = 3.5 + 3.2 * p.sin();
                    let v = grow * (0.55 + 0.45 * p.cos());
                    out.push(if m & 4 == 0 { (x, y, v, part(k, strands)) } else { (y, x, v, part(k, strands)) });
                }
            }
        }
        74 => {
            let len = 5.0 + b * 0.15;
            let n = 2 + usize::from(c.a % 6);
            for k in 0..n {
                let w = 1.0 + part(k, n) * (0.5 + 0.2 * mf);
                let th = 1.1 * (t * TAU * w).cos();
                let x0 = 7.0 * (k as f32 + 0.5) / n as f32;
                out.push((x0 + len * th.sin() * 0.6, len * th.cos(), 1.0, part(k, n)));
            }
        }
        75 => {
            let k1 = 2.0 + a % 5.0;
            for k in 0..n {
                let p = t * TAU * 1.0 * spin + part(k, n) * TAU;
                let r2 = 0.8 + 0.12 * b;
                out.push((3.5 + (3.6 - r2) * p.cos() + r2 * (p * k1).cos(), 3.5 + (3.6 - r2) * p.sin() - r2 * (p * k1).sin(), 1.0, part(k, n)));
            }
        }
        76 => {
            let rings = 1 + usize::from(c.a % 4);
            for ring in 0..rings {
                let r = 3.5 - ring as f32;
                for k in 0..n {
                    let dir = if ring % 2 == 0 { 1.0 } else { -1.0 };
                    let q = (t * (1.0 + b % 3.0) * 0.8 * dir + part(k, n)).rem_euclid(1.0) * 4.0;
                    let e = q.fract() * 2.0 * r;
                    let p = match q as i32 {
                        0 => (3.5 - r + e, 3.5 - r),
                        1 => (3.5 + r, 3.5 - r + e),
                        2 => (3.5 + r - e, 3.5 + r),
                        _ => (3.5 - r, 3.5 + r - e),
                    };
                    out.push((p.0, p.1, 1.0, part(ring, rings)));
                }
            }
        }
        77 | 78 => {
            let steps = if c.kind == 77 { 26 } else { 14 };
            let now = (t * steps as f32 * 1.1) as i32;
            for k in 0..n {
                let (mut x, mut y) = (px.round(), py.round());
                for s in 0..now.min(steps) {
                    let h = hash(seed + k as u32 * 37, s, 5);
                    let (dx, dy) = if c.kind == 77 {
                        [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][((hash(seed + k as u32 * 37, s / 2, 5)) * 3.99) as usize]
                    } else {
                        [(1.0, 2.0), (2.0, 1.0), (-1.0, 2.0), (-2.0, 1.0), (1.0, -2.0), (2.0, -1.0), (-1.0, -2.0), (-2.0, -1.0)][(h * 7.99) as usize]
                    };
                    let inside = |v: f32, d: f32| if (0.0..=7.0).contains(&(v + d)) { v + d } else { v - d };
                    x = inside(x, dx).clamp(0.0, 7.0);
                    y = inside(y, dy).clamp(0.0, 7.0);
                }
                out.push((x, y, if now <= steps { 1.0 } else { 0.0 }, part(k, n)));
            }
        }
        79 => {
            let n = 2 + usize::from(c.a % 5);
            for k in 0..n {
                let x = if k == 0 { px } else { (hash(seed, k as i32, 1) * 7.0).round() };
                let land = if k == 0 { py.max(2.0) } else { 2.0 + (hash(seed, k as i32, 2) * 5.0).round() };
                let lt = t * 1.6 - part(k, n) * 0.6;
                if lt < 0.0 {
                    continue;
                }
                let y = lt * 16.0 - 1.0;
                if y < land {
                    out.push((x, y, 1.0, part(k, n)));
                } else {
                    let r = (y - land) * 0.35;
                    let v = (1.0 - r / 4.0).max(0.0);
                    for j in 0..16 {
                        let th = part(j, 16) * TAU;
                        out.push((x + r * th.cos(), land + r * th.sin() * 0.6, v * 0.8, part(k, n)));
                    }
                }
            }
        }
        80 => {
            let n = 4 + usize::from(c.a % 6);
            let th = [0.25, 0.75, 0.35, 0.65, 0.5, 0.1, 0.9, 0.2][usize::from(m)] * PI;
            for k in 0..n {
                let lt = t * 1.7 - hash(seed, k as i32, 4) * 0.7;
                if !(0.0..1.0).contains(&lt) {
                    continue;
                }
                let across = (hash(seed, k as i32, 1) - 0.5) * 11.0;
                let along = lt * 13.0 - 6.5;
                out.push((3.5 + th.cos() * along - th.sin() * across, 3.5 + th.sin() * along + th.cos() * across, 1.0, part(k, n)));
            }
        }
        81 => {
            let n = 1 + usize::from(c.a % 4);
            for k in 0..n {
                let lt = t * 1.5 - part(k, n) * 0.5;
                if lt < 0.0 {
                    continue;
                }
                let x = if k == 0 { px } else { 1.0 + hash(seed, k as i32, 1) * 5.0 };
                let top = 1.0 + hash(seed, k as i32, 2) * 2.5;
                if lt < 0.35 {
                    let e = 1.0 - (1.0 - lt / 0.35).powi(2);
                    out.push((x, 7.5 + (top - 7.5) * e, 0.7, 0.0));
                } else {
                    let e = (lt - 0.35) / 0.65;
                    let sparks = 6 + usize::from(m);
                    for j in 0..sparks {
                        let th = part(j, sparks) * TAU + k as f32;
                        let r = 4.2 * (1.0 - (1.0 - e).powi(3));
                        out.push((x + r * th.cos(), top + r * th.sin() + e * e * 2.5, (1.0 - e).max(0.0), part(j, sparks)));
                    }
                }
            }
        }
        82 => {
            let n = 6 + usize::from(c.a % 4);
            let p = t * TAU;
            let goal = (px + 3.0 * (p * (1.0 + mf % 3.0)).sin(), py + 3.0 * (p * (1.0 + b % 3.0)).cos() - 3.0);
            for k in 0..n {
                let h = |j| hash(seed, k as i32, j);
                let late = h(1) * 0.12;
                let (gx, gy) = (px + 3.0 * ((p - late * TAU) * (1.0 + mf % 3.0)).sin(), goal.1);
                out.push((bounce(gx + 2.6 * (p * 3.0 * h(2) + h(3) * 6.0).sin()), bounce(gy + 2.6 * (p * 3.0 * h(4) + h(5) * 6.0).cos()), 0.9, part(k, n)));
            }
        }
        83 | 84 => {
            let every = 1 + usize::from(c.a % 3);
            let len = 2 + usize::from(c.b % 4);
            for lane in (0..8).step_by(every) {
                let late = hash(seed, lane as i32, 1) * 0.35 * (mf / 7.0);
                let lt = (t - late) * 1.5;
                if lt < 0.0 {
                    continue;
                }
                let dir = (lane / every) % 2 == 0 || m & 1 == 1;
                for k in 0..len {
                    let s = lt * (9.0 + len as f32) - 1.0 - k as f32;
                    let s = if dir { s } else { 7.0 - s };
                    let id = lane as f32 / 7.0;
                    out.push(if c.kind == 83 { (s, lane as f32, 1.0, id) } else { (lane as f32, s, 1.0, id) });
                }
            }
        }
        85 => {
            for k in 0..n {
                let s = t * 10.0 - 0.5;
                let w = 1.0 + a * 0.22;
                let q = px + (k as f32 - (n - 1) as f32 / 2.0) * 2.5 + w * (tri(s / (2.0 + b % 4.0) + 0.25) * 2.0 - 1.0);
                out.push(if m & 4 == 0 { (q, s, 1.0, part(k, n)) } else { (7.0 - s, q, 1.0, part(k, n)) });
            }
        }
        86 => {
            let n = 2 + usize::from(c.a % 4);
            for k in 0..n {
                let h = if c.b & 1 == 0 { 1.0 - t } else { t };
                let th = part(k, n) * TAU + spin * t * TAU * (0.8 + 0.12 * b);
                let r = 6.5 * h.powf(0.8);
                out.push((px + r * th.cos(), py + r * th.sin(), 1.0, part(k, n)));
            }
        }
        87 => {
            let p = t * (2.0 + a % 3.0);
            let x = 1.0 + 5.0 * tri(p * 0.5);
            let y = bounce(py + t * (8.0 + b * 1.3));
            out.push((x, y, 1.0, 0.5));
            let ahead = |d: f32| bounce(py + (t + d) * (8.0 + b * 1.3)).clamp(1.0, 6.0);
            for k in -1..=1 {
                out.push((0.0, ahead(0.02) * 0.6 + y * 0.4 + k as f32, 0.9, 0.0));
                out.push((7.0, ahead(0.05) * 0.5 + y * 0.5 + k as f32, 0.9, 1.0));
            }
        }
        88 => {
            let n = 4 + usize::from(c.a % 5);
            let leave = smooth((t - 0.55) / 0.45) * 6.0;
            for k in 0..n {
                let p = |j: i32| noise(seed + j as u32, t * (5.0 + mf), k as f32 * 3.7) - 0.5;
                let grow = 2.0 + b * 0.35 + leave;
                out.push((px + p(1) * 2.0 * grow, py + p(2) * 2.0 * grow, 0.9, part(k, n)));
            }
        }
        89 => {
            let n = 2 + usize::from(c.a % 3);
            let h = (t / 0.75).min(1.0);
            for k in 0..n {
                let (sx, sy) = [(0.0, 0.0), (7.0, 7.0), (7.0, 0.0), (0.0, 7.0)][k % 4];
                let (mx, my) = ((sx + px) / 2.0 + (py - sy) * 0.12 * (b - 7.0) * 0.5, (sy + py) / 2.0 - (px - sx) * 0.12 * (b - 7.0) * 0.5);
                let q = |s: f32, m: f32, e: f32| (1.0 - h) * (1.0 - h) * s + 2.0 * h * (1.0 - h) * m + h * h * e;
                out.push((q(sx, mx, px), q(sy, my, py), 1.0, part(k, n)));
            }
            if t > 0.72 {
                let r = (t - 0.72) * (6.0 + mf);
                for k in 0..10 {
                    let th = part(k, 10) * TAU;
                    out.push((px + r * th.cos(), py + r * th.sin(), 0.9 - t * 0.6, 0.5));
                }
            }
        }
        90 => {
            // Een touwtje dat getikt wordt: staande trilling die uitdempt.
            let modes = 1.0 + a % 4.0;
            for k in 0..15 {
                let s = k as f32 / 2.0;
                let amp = (3.4 - 0.08 * b) * (1.0 - t).powf(0.8);
                let q = 3.5 + amp * (s / 7.0 * PI * modes).sin() * (t * TAU * (2.0 + mf % 4.0)).cos();
                out.push(if m & 4 == 0 { (s, q, 1.0, s / 7.0) } else { (q, s, 1.0, s / 7.0) });
            }
        }
        _ => {
            // Wissel: punten op een cirkel die van plaats ruilen.
            let n = 3 + usize::from(c.a % 5);
            let jump = 1 + usize::from(c.b % 3);
            let phase = t * 3.0;
            let (hop, f) = (phase.floor(), smooth(phase.fract() * 1.4));
            for k in 0..n {
                let pos = |h: f32| {
                    let th = ((k as f32 + h * jump as f32) / n as f32) * TAU + mf * 0.2;
                    (3.5 + 3.2 * th.cos(), 3.5 + 3.2 * th.sin())
                };
                let (p, q) = (pos(hop), pos(hop + 1.0));
                out.push((p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f, 1.0, part(k, n)));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Lijnen
// ---------------------------------------------------------------------------

type Segment = ((f32, f32), (f32, f32), f32);

fn lines(c: Code, at: (f32, f32)) -> Movie {
    let mut out = Canvas::new();
    let keep = [0.0, 0.3, 0.45, 0.55, 0.62, 0.68, 0.73, 0.78, 0.82, 0.85, 0.87, 0.89, 0.905, 0.92, 0.93, 0.94][usize::from(c.c)];
    let mut segs: Vec<Segment> = Vec::new();
    for f in 0..FRAMES {
        out.trail(f, keep, 0.04);
        let t = f as f32 / FRAMES as f32;
        segs.clear();
        segments(c, at, t, &mut segs);
        for i in 0..CELLS {
            let p = cell_pos(i);
            let (img, n) = images(c.sym, p);
            for &(p, q, id) in &segs {
                let d = img[..n].iter().map(|&x| segment_distance(x, p, q)).fold(f32::INFINITY, f32::min);
                let v = gauss(d, 0.58);
                if v > 0.05 {
                    out.put(f, i, v, tint(c.map, v, id, t, id, cell_pos(i), at));
                }
            }
        }
    }
    out.finish(false)
}

fn segment_distance((x, y): (f32, f32), (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let l = dx * dx + dy * dy;
    let k = if l < 1e-6 { 0.0 } else { (((x - ax) * dx + (y - ay) * dy) / l).clamp(0.0, 1.0) };
    (x - ax - k * dx).hypot(y - ay - k * dy)
}

fn segments(c: Code, (px, py): (f32, f32), t: f32, out: &mut Vec<Segment>) {
    let (a, b) = (f32::from(c.a), f32::from(c.b));
    let m = c.motion & 7;
    let mf = f32::from(m);
    let spin = if m & 4 == 0 { 1.0 } else { -1.0 };
    let turns = 0.5 + 0.25 * (mf % 4.0);
    let ray = |x: f32, y: f32, th: f32, r: f32| (x + r * th.cos(), y + r * th.sin());
    let ring = |out: &mut Vec<Segment>, x: f32, y: f32, r: f32, n: usize, rot: f32, id: f32| {
        for k in 0..n {
            let th = |k: usize| rot + k as f32 / n as f32 * TAU;
            out.push((ray(x, y, th(k), r), ray(x, y, th(k + 1), r), id));
        }
    };
    match c.kind {
        92 => {
            let n = 1 + c.a % 5;
            let len = 2.0 + b * 0.5;
            for k in 0..n {
                let th = spin * t * TAU * turns + f32::from(k) / f32::from(n) * TAU;
                out.push(((px, py), ray(px, py, th, len), f32::from(k) / f32::from(n)));
            }
        }
        93 | 94 => {
            let n = if c.kind == 93 { 4 } else { 3 };
            let many = 1 + usize::from(c.a % 3);
            for k in 0..many {
                let h = (t * (1.0 + b % 2.0) + k as f32 / many as f32).rem_euclid(1.0);
                let r = if c.a & 8 == 0 { h * 7.5 } else { (1.0 - h) * 7.5 };
                ring(out, px, py, r, n, spin * t * TAU * turns * 0.5 + b * 0.2, k as f32 / many as f32);
            }
        }
        95 => {
            let open = tri(t * (1.0 + a % 3.0)) * PI * 0.5;
            let base = b * TAU / 16.0;
            for s in [-1.0, 1.0] {
                let th = base + s * open;
                out.push((ray(px, py, th, 9.0), ray(px, py, th + PI, if m & 1 == 0 { 9.0 } else { 0.0 }), if s > 0.0 { 1.0 } else { 0.0 }));
            }
        }
        96 => {
            let n = 2 + c.a % 5;
            let base = b * TAU / 16.0;
            let width = PI * (0.3 + 0.1 * mf);
            for k in 0..n {
                let start = f32::from(k) / f32::from(n) * 0.5;
                let lt = (t - start) / 0.45;
                if (0.0..1.0).contains(&lt) {
                    let th = base + (f32::from(k) / f32::from(n - 1) - 0.5) * width;
                    out.push((ray(px, py, th, 9.0 * (lt * 1.6 - 0.6).max(0.0)), ray(px, py, th, 9.0 * (lt * 2.0).min(1.0)), f32::from(k) / f32::from(n)));
                }
            }
        }
        97 => {
            let seed = u32::from(c.a) * 16 + u32::from(c.b) + 97;
            let p = |k: i32| {
                let th = hash(seed, k, 1) * TAU;
                let s = 7.0 + 7.0 * hash(seed, k, 2) + mf;
                (bounce(px + th.cos() * s * t), bounce(py + th.sin() * s * t))
            };
            out.push((p(1), p(2), 0.0));
            if m & 1 == 1 {
                out.push((p(2), p(3), 1.0));
            }
        }
        98 => {
            let n = 3 + c.a % 4;
            for k in 0..n {
                let th = f32::from(k) / f32::from(n) * TAU + spin * t * (1.0 + b * 0.3);
                let r = 2.0 + 3.0 * tri(t * 1.5 + f32::from(k) * mf * 0.1);
                let (p, q) = (ray(px, py, th, r), ray(px, py, th + TAU / f32::from(n), r));
                out.push(((px, py), p, 0.0));
                if t > 0.25 {
                    out.push((p, q, 1.0));
                }
            }
        }
        99 => {
            let n = 3 + usize::from(c.a % 5);
            let h = if c.b & 1 == 0 { t } else { tri(t) };
            ring(out, px, py, h * 8.0, n, spin * t * turns * 2.0 + b * 0.15, 0.0);
            if t > 0.3 {
                ring(out, px, py, (h - 0.3).max(0.0) * 8.0, n, -spin * t * turns * 2.0, 1.0);
            }
        }
        100 => {
            let k = 2.0 + a % 4.0;
            out.push(((px, py), ray(px, py, spin * t * TAU * k * 0.5 - PI / 2.0, 4.5 + b * 0.3), 0.0));
            out.push(((px, py), ray(px, py, spin * t * TAU * 0.5 + mf * 0.4, 2.8), 1.0));
        }
        101 => {
            let (cx, cy): (f32, f32) = [(3.5, 8.0), (-1.0, 3.5), (3.5, -1.0), (8.0, 3.5)][usize::from(c.a % 4)];
            let mid = (3.5 - cy).atan2(3.5 - cx);
            let th = mid + (tri(t * (1.0 + b % 2.0)) * 2.0 - 1.0) * (0.9 + 0.1 * mf) * spin;
            out.push((ray(cx, cy, th, 1.0), ray(cx, cy, th, 9.5), tri(t)));
            if c.b & 2 != 0 {
                let th = mid - (tri(t * (1.0 + b % 2.0)) * 2.0 - 1.0) * (0.9 + 0.1 * mf) * spin;
                out.push((ray(cx, cy, th, 1.0), ray(cx, cy, th, 9.5), 1.0 - tri(t)));
            }
        }
        _ => {
            // Laserhek: evenwijdige lijnen die langs elkaar schuiven.
            let n = 1 + c.a % 3;
            let th = b * PI / 16.0;
            for k in 0..n {
                for (s, rot) in [(1.0, th), (-1.0, th + if m & 1 == 0 { PI / 2.0 } else { 0.0 })] {
                    let d = s * (tri(t * (0.5 + 0.25 * (mf % 4.0)) + f32::from(k) / f32::from(n) * 0.5) * 9.0 - 4.5);
                    let (mx, my) = (3.5 - rot.sin() * d, 3.5 + rot.cos() * d);
                    out.push((ray(mx, my, rot, 8.0), ray(mx, my, rot + PI, 8.0), if s > 0.0 { 0.0 } else { 1.0 }));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Doorlopende velden
// ---------------------------------------------------------------------------

fn flow(c: Code, at: (f32, f32)) -> Movie {
    let mut out = Canvas::new();
    for f in 0..FRAMES {
        let t = f as f32 / FRAMES as f32;
        for i in 0..CELLS {
            let p = cell_pos(i);
            let (img, n) = images(c.sym, p);
            let mut best = (0.0f32, 0.0f32);
            for &(x, y) in &img[..n] {
                let (v, d) = flow_at(c, at, x, y, t);
                if v > best.0 {
                    best = (v, d);
                }
            }
            let (mut v, d) = best;
            if c.sym == 7 && (p.0 as i32 + p.1 as i32).rem_euclid(2) == 1 {
                v = (1.0 - v).max(0.0) * 0.8;
            }
            if v > 0.004 {
                out.put(f, i, v, tint(c.map, v, d, t, d, p, at));
            }
        }
    }
    out.finish(true)
}

fn flow_at(c: Code, (px, py): (f32, f32), x: f32, y: f32, t: f32) -> (f32, f32) {
    let (a, b, k) = (f32::from(c.a), f32::from(c.b), f32::from(c.c));
    let m = c.motion;
    let mf = f32::from(m);
    // Hele rondjes, zodat het veld naadloos doorloopt.
    let n = 1.0 + mf % 3.0;
    let spin = if m & 8 == 0 { 1.0 } else { -1.0 };
    let seed = u32::from(c.a) * 16 + u32::from(c.b) + 1000 * u32::from(c.kind) + u32::from(m) * 77;
    let (dx, dy) = (x - px, y - py);
    let r = dx.hypot(dy);
    let ang = dy.atan2(dx);
    let (xi, yi) = (x.round() as i32, y.round() as i32);
    let p = t * TAU;
    let wave = |v: f32| 0.5 + 0.5 * v.sin();
    let sharp = |v: f32| smooth((v - 0.35) / 0.4);
    // Ruis die na één rondje weer op hetzelfde uitkomt.
    let ring = |s: u32, x: f32, y: f32, r: f32| {
        let (nx, ny) = (p.cos() * r, p.sin() * r);
        noise(s, x + nx + 20.0, y + ny + 20.0)
    };
    match c.kind {
        112 => {
            let f = 0.35 + 0.06 * a;
            let v = ((x * f + p * n).sin() + (y * (0.3 + 0.07 * b) - p).sin() + ((x + y) * 0.4 + p).sin() + (r * (0.5 + 0.06 * k) - p * n * spin).sin()) / 4.0;
            (sharp(0.5 + 0.7 * v), 0.5 + 0.5 * v)
        }
        113 => {
            let (qx, qy) = (3.5 + 3.5 * (p * spin + b * 0.4).cos(), 3.5 + 3.5 * (p * spin + b * 0.4).sin());
            let f = 1.0 + a * 0.12;
            let v = wave(r * f - p * n) * wave((x - qx).hypot(y - qy) * f);
            (sharp(v * 1.6), v)
        }
        114 => {
            let th = spin * p * 0.25 + b * 0.1;
            let z = (0.22 + 0.02 * a) * (1.0 + 0.3 * p.sin());
            let (u, v) = ((dx * th.cos() - dy * th.sin()) * z, (dx * th.sin() + dy * th.cos()) * z);
            let on = (u.floor() as i32 + v.floor() as i32).rem_euclid(2);
            (if on == 0 { 1.0 } else { 0.0 }, (r / 9.0).min(1.0))
        }
        115 => {
            let th = spin * p * 0.5 * n.min(2.0) + b * 0.2;
            let s = dx * th.cos() + dy * th.sin();
            let v = wave(s * (0.6 + 0.12 * a) + p * (k % 3.0));
            (sharp(v), v)
        }
        116 => {
            let arms = 2.0 + a % 6.0;
            let v = wave(ang * arms + spin * p * n) * 0.5 + wave(r * (0.5 + 0.1 * b) - p * (1.0 + k % 2.0)) * 0.5 + 0.25 * (ang * arms * 2.0 - p).sin();
            (sharp(v), (r / 8.0).min(1.0))
        }
        117 => {
            let q = dx.abs().max(dy.abs());
            let v = wave(q * (0.7 + 0.13 * a) - spin * p * n + if b > 7.0 { ang } else { 0.0 });
            (sharp(v), (q / 7.0).min(1.0))
        }
        118 => {
            let rings = (r * (0.35 + 0.05 * k) - spin * t * n * 2.0).floor() as i32;
            let arms = 2.0 + (a % 5.0) * 2.0;
            let sector = ((ang / TAU + 0.5) * arms + t * (b % 3.0) * 2.0).floor() as i32;
            (if (rings + sector).rem_euclid(2) == 0 { 1.0 } else { 0.0 }, (rings.rem_euclid(5)) as f32 / 4.0)
        }
        119 => {
            let arms = 1.0 + a % 4.0;
            let v = wave(ang * arms * spin + (r + 0.6).ln() * (1.0 + 0.35 * b) - p * n);
            (sharp(v), v)
        }
        120 => {
            let balls = 2 + i32::from(c.a % 4);
            let s: f32 = (0..balls)
                .map(|j| {
                    let h = |q| hash(seed, j, q);
                    let bx = 3.5 + 3.2 * (p * (1.0 + (h(1) * 2.0).floor()) + h(2) * TAU).sin();
                    let by = 3.5 + 3.2 * (p * (1.0 + (h(3) * 2.0).floor()) * spin + h(4) * TAU).cos();
                    (0.9 + 0.08 * b) / ((x - bx).powi(2) + (y - by).powi(2) + 0.4)
                })
                .sum();
            (smooth((s - 0.35) / 0.35), (s * 0.5).min(1.0))
        }
        121 => {
            let (fx, fy) = ((1.0 + a % 4.0) * PI / 7.0, (1.0 + b % 4.0) * PI / 7.0);
            let s = (x * fx).cos() * (y * fy).cos() - if c.a & 4 != 0 { (x * fy).cos() * (y * fx).cos() } else { 0.0 };
            let v = s * (p * n).cos();
            (sharp(v.abs() * 1.4), if v > 0.0 { 1.0 } else { 0.0 })
        }
        122 => {
            let gap = 2.0 + a % 3.0;
            let (sx, sy) = (x + spin * t * gap * n, y + if c.b & 1 == 0 { 0.0 } else { t * gap });
            let q = |v: f32| (v + gap / 2.0).rem_euclid(gap) - gap / 2.0;
            let pulse = 0.6 + 0.5 * (p * n + (xi / 2 + yi / 2) as f32 * (b / 4.0).floor()).sin();
            let stagger = if c.b & 2 == 0 { 0.0 } else { (y / gap).round() * gap / 2.0 };
            (gauss(q(sx + stagger).hypot(q(sy)), pulse.max(0.2) * 1.1), pulse.min(1.0))
        }
        123 => {
            let s = 1 + i32::from(c.a % 4);
            let odd = (xi.div_euclid(s) + yi.div_euclid(s)).rem_euclid(2);
            let w = wave(p * n + r * 0.08 * b);
            let v = if odd == 0 { w } else { 1.0 - w };
            (sharp(v), odd as f32)
        }
        124 => {
            let s = 2.0 + a % 3.0;
            let over = (x / s).floor() as i32 + (y / s).floor() as i32;
            let (h, v) = (wave(x * 0.9 - spin * p * n), wave(y * 0.9 - p * n));
            let horizontal = (over + i32::from(c.b & 1)).rem_euclid(2) == 0;
            let v = if horizontal { h } else { v };
            (sharp(v * 1.15), if horizontal { 0.0 } else { 1.0 })
        }
        125 => {
            let base = match m % 4 {
                0 => 7.0 - y,
                1 => y,
                2 => x,
                _ => 7.0 - x,
            };
            let side = if m % 4 < 2 { x } else { y };
            let q = noise(seed, side * (0.5 + 0.06 * a) + 9.0, (base * 0.6 - t * 8.0).rem_euclid(8.0)) * 0.6 + ring(seed + 5, side * 0.5, base * 0.5, 1.5) * 0.5;
            let v = q * 1.5 - base * (0.09 + 0.008 * b);
            (smooth(v * 1.5), (base / 8.0).clamp(0.0, 1.0))
        }
        126 => {
            let side = if m & 4 == 0 { x } else { y };
            let depth = if m & 4 == 0 { y } else { x };
            let level = 3.6 + (0.6 + 0.14 * a) * (side * (0.5 + 0.07 * b) + p * n * spin).sin() + 0.8 * (side * 0.9 - p).sin() + 0.8 * p.cos();
            let under = depth - level;
            (if under < -0.5 { 0.0 } else { (0.45 + 0.6 * gauss(under, 0.8)).min(1.0) * smooth(under + 1.0) }, (under / 5.0).clamp(0.0, 1.0))
        }
        127 | 128 => {
            let (lane, h) = if m & 1 == 0 { (xi, 7.0 - y) } else { (yi, x) };
            let level = |q: i32| {
                let w = 1.0 + (hash(seed, q, 1) * 4.0).floor();
                0.15 + 0.85 * (0.5 + 0.5 * (p * w + hash(seed, q, 2) * TAU).sin()) * (0.5 + 0.5 * hash(seed, q, 3))
            };
            let l = level(lane / (1 + i32::from(c.c % 2)));
            if c.kind == 127 {
                let top = l * 8.0;
                (if h < top - 0.5 { 0.75 } else { gauss(h - top + 0.5, 0.6) }, (h / 7.0).clamp(0.0, 1.0))
            } else {
                let q = (h - 3.5).abs();
                (smooth(l * 4.2 - q + 0.5), (q / 3.5).min(1.0))
            }
        }
        129 => {
            let (s, q) = if m & 4 == 0 { (x, y) } else { (y, x) };
            let centre = 2.0 + 0.1 * b + 1.6 * (s * 0.5 + p).sin() + 1.2 * (s * (0.8 + 0.05 * a) - p * n).sin();
            let v = gauss(q - centre - 1.0, 1.6) * (0.5 + 0.6 * ring(seed, s * 0.9, 0.0, 1.2));
            (v * 1.2, ((q - centre) / 5.0 + 0.4).clamp(0.0, 1.0))
        }
        130 => {
            let drops = 3 + i32::from(c.a % 4);
            let (mut v, mut u) = (0.0f32, 0.0);
            for j in 0..drops {
                let (sx, sy) = if j == 0 { (px, py) } else { (hash(seed, j, 1) * 7.0, hash(seed, j, 2) * 7.0) };
                let age = (t + j as f32 / drops as f32).rem_euclid(1.0);
                let g = gauss((x - sx).hypot(y - sy) - age * (5.0 + 0.3 * b), 0.6) * (1.0 - age);
                if g > v {
                    (v, u) = (g, j as f32 / drops as f32);
                }
            }
            (v, u)
        }
        131 => {
            let strikes = 2 + i32::from(c.a % 3);
            let slot = (t * strikes as f32).floor() as i32;
            let lt = (t * strikes as f32).fract();
            let start = hash(seed, slot, 1) * 7.0;
            let mut sx = start;
            for q in 0..yi.clamp(0, 7) {
                sx += (hash(seed, slot * 10 + q, 2) - 0.5) * 2.6;
            }
            let bolt = if (xi as f32 - sx.round()).abs() < 0.5 { 1.0 } else { 0.0 };
            let blink = if lt < 0.12 || (0.2..0.3).contains(&lt) { 1.0 } else { (0.6 - lt).max(0.0) };
            let sky = if lt < 0.08 { 0.45 } else { 0.0 };
            let rain = if hash(seed + 3, xi, (y - t * 16.0).rem_euclid(16.0) as i32) > 0.9 - 0.01 * b { 0.35 } else { 0.0 };
            ((bolt * blink).max(sky).max(rain), if bolt > 0.0 { 0.0 } else { 1.0 })
        }
        132 => {
            let beat = (t * 12.0).floor() as i32;
            let shift = ((hash(seed, yi, beat) - 0.5) * (2.0 + a)).round();
            let on = hash(seed, (x + shift) as i32 / (1 + i32::from(c.b % 3)), beat / 3) > 0.55;
            let line = hash(seed, yi, beat + 100) > 0.8;
            (
                if line {
                    1.0
                } else if on {
                    0.65
                } else {
                    0.0
                },
                hash(seed, yi, beat / 2),
            )
        }
        133 => {
            let sweep = (ang / TAU - spin * t * (1.0 + a % 2.0)).rem_euclid(1.0);
            let sweep = if spin > 0.0 { 1.0 - sweep } else { sweep };
            let trail = (1.0 - (1.0 - sweep) * (1.5 + 0.2 * k)).max(0.0);
            let blip = if hash(seed, xi, yi) > 0.86 { (1.0 - (1.0 - sweep) * 1.1).max(0.0) } else { 0.0 };
            ((trail * 0.75).max(blip), if blip > trail * 0.75 { 1.0 } else { (r / 10.0).min(0.8) })
        }
        134 => {
            let q = (t * n).fract();
            let beat = gauss(q - 0.12, 0.07) + 0.75 * gauss(q - 0.34, 0.08);
            let size = 1.2 + (2.2 + 0.2 * a) * beat;
            let d = match c.b % 4 {
                0 => r,
                1 => dx.abs().max(dy.abs()),
                2 => dx.abs() + dy.abs(),
                _ => dx.abs().min(dy.abs()) * 2.5 + r * 0.3,
            };
            (smooth(size - d + 0.5) * (0.35 + 0.75 * beat).min(1.0), (d / 5.0).min(1.0))
        }
        135 => {
            let v = ring(seed, x * (0.28 + 0.03 * a), y * (0.28 + 0.03 * b), 0.8 * n) * 0.7 + ring(seed + 9, x * 0.7, y * 0.7, 0.5) * 0.4;
            (smooth((v - 0.45) / 0.25), v.min(1.0))
        }
        136 => {
            let blobs = 3 + i32::from(c.a % 3);
            let s: f32 = (0..blobs)
                .map(|j| {
                    let h = |q| hash(seed, j, q);
                    let by = 3.5 + 4.2 * (p + h(1) * TAU).cos();
                    let bx = 0.8 + 5.4 * (j as f32 + 0.5) / blobs as f32 + 0.8 * (p * 2.0 + h(2) * TAU).sin();
                    let wide = 1.0 + h(3) * (0.6 + 0.05 * b);
                    wide / ((x - bx).powi(2) + (y - by).powi(2) * 0.6 + 0.5)
                })
                .sum();
            (smooth((s - 0.4) / 0.4), (y / 7.0).clamp(0.0, 1.0))
        }
        137 => {
            let (s, q) = if m & 4 == 0 { (x, y) } else { (y, x) };
            let th = p * n * spin + q * (0.25 + 0.05 * a);
            let w = 3.0 * th.cos();
            let on = (s - 3.5 - 0.6 * (p + q * 0.1 * b).sin()).abs() <= w.abs() + 0.3;
            (if on { 0.35 + 0.65 * th.cos().abs() } else { 0.0 }, if w > 0.0 { 0.0 } else { 1.0 })
        }
        138 => {
            let (s, q) = if m & 4 == 0 { (x, y) } else { (y, x) };
            let w = 2.0 + a % 3.0;
            let open = wave(p * n - (s / w).floor() * (0.3 + 0.08 * b));
            let at = (s.rem_euclid(w) + 0.5) / w;
            (if at < open { 0.5 + 0.5 * open } else { 0.0 }, (q / 7.0).clamp(0.0, 1.0))
        }
        139 => {
            let s = [4.0, 8.0 / 3.0][usize::from(c.a % 2)];
            let (tx, ty) = ((x / s).floor(), (y / s).floor());
            let (lx, ly) = (x - tx * s - (s - 1.0) / 2.0, y - ty * s - (s - 1.0) / 2.0);
            let dir = if (tx as i32 + ty as i32).rem_euclid(2) == 0 { 1.0 } else { -1.0 };
            let v = wave(ly.atan2(lx) * (1.0 + b % 3.0) + dir * p * n);
            (sharp(v), (tx + ty * 2.0).rem_euclid(5.0) / 4.0)
        }
        140 => {
            let lanes = 1 + i32::from(c.a % 4);
            let (s, q) = if m & 4 == 0 { (x, yi) } else { (y, xi) };
            let lane = q.div_euclid(lanes);
            let dir = if lane.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
            let s = (s + dir * t * 8.0 * n).rem_euclid(8.0);
            let block = (s / (1.0 + b % 3.0)).floor() as i32;
            (if hash(seed, lane, block) > 0.45 { 1.0 } else { 0.0 }, hash(seed, lane, block + 50))
        }
        141 => {
            let beat = (t * 4.0 * n).floor() as i32;
            let lt = (t * 4.0 * n).fract();
            let q = if m & 4 == 0 || (m & 2 == 2 && beat % 2 == 1) { xi } else { yi };
            let wide = 1 + i32::from(c.a % 3);
            (if hash(seed, q.div_euclid(wide), beat) > 0.5 { 1.0 - lt * (0.3 + 0.04 * b) } else { 0.0 }, hash(seed, q, beat + 9))
        }
        142 => {
            let beat = (t * 4.0 * n).floor() as i32;
            let lt = (t * 4.0 * n).fract();
            let (w, h) = (1 + i32::from(c.a & 3), 1 + i32::from(c.a >> 2));
            let cell = (xi.div_euclid(w), yi.div_euclid(h));
            let id = hash(seed + beat as u32 * 31, cell.0, cell.1);
            (if id > 0.62 { 1.0 - lt * (0.4 + 0.035 * b) } else { 0.0 }, (id - 0.62) / 0.38)
        }
        143 => {
            let (s, lane) = if m & 4 == 0 { (xi, yi) } else { (yi, xi) };
            let hits = 1 + (hash(seed, lane, 1) * 5.0) as i32;
            let on = (s * hits + (hash(seed, lane, 2) * 8.0) as i32).rem_euclid(8) < hits;
            let head = (t * 8.0 * n).rem_euclid(8.0);
            let since = (head - s as f32).rem_euclid(8.0);
            let hot = (1.0 - since / (1.5 + 0.2 * b)).max(0.0);
            (if on { 0.18 + 0.82 * hot } else { hot * 0.22 }, lane.rem_euclid(8) as f32 / 7.0)
        }
        _ => {
            // Dansvloer: grote tegels die op de maat van kleur en helderheid wisselen.
            let s = 2 + i32::from(c.a % 2) * 2;
            let beat = (t * 4.0 * n).floor() as i32;
            let lt = (t * 4.0 * n).fract();
            let id = (xi.div_euclid(s) + yi.div_euclid(s) * (1 + i32::from(c.b % 4)) + beat).rem_euclid(4);
            (if id == 3 { 0.0 } else { (1.0 - 0.28 * id as f32) * (1.0 - 0.5 * lt) }, id as f32 / 3.0)
        }
    }
}

// ---------------------------------------------------------------------------
// Plaatjes
// ---------------------------------------------------------------------------

fn picture(c: Code, at: (f32, f32)) -> Movie {
    let me = usize::from(c.kind - PICTURES) % SPRITES.len();
    let other = (usize::from(c.a) * 16 + usize::from(c.b)) % SPRITES.len();
    let seed = u32::from(c.kind) * 256 + u32::from(c.a) * 16 + u32::from(c.b);
    let pix = |s: usize, x: f32, y: f32| sprites::lit(s, x.round() as i32, y.round() as i32);
    let k = f32::from(c.c) / 15.0;
    let mut out = Canvas::new();
    for f in 0..FRAMES {
        let t = f as f32 / (FRAMES - 1) as f32;
        for i in 0..CELLS {
            let (x, y) = cell_pos(i);
            let id = hash(seed, x as i32, y as i32);
            let show = |x: f32, y: f32| if pix(me, x, y) { 1.0 } else { 0.0 };
            let r = (x - at.0).hypot(y - at.1) / 9.0;
            let hold = 1.0 - smooth((t - 0.7) / 0.3);
            let v: f32 = match c.motion {
                0 => {
                    let s = (t * 1.1 - 0.5) * 17.0;
                    match c.c % 4 {
                        0 => show(x - s, y),
                        1 => show(x + s, y),
                        2 => show(x, y - s),
                        _ => show(x, y + s),
                    }
                }
                1 => show(x, y) * smooth((t * 2.2 - r) * 5.0) * hold,
                2 => show(x, y) * if id < t * 2.2 && id > t * 2.2 - 1.3 { 1.0 } else { 0.0 },
                3 => {
                    let n = (y * 8.0 + x) / 64.0;
                    show(x, y) * smooth((t * 1.8 - n) * 14.0) * hold
                }
                4 => {
                    let q = (t * 2.2).min(1.0);
                    let h = (1.0 - q).powi(2) * 9.0 - (if t > 0.45 { ((t - 0.45) * 9.0).sin().abs() * (0.75 - t).max(0.0) * 6.0 } else { 0.0 });
                    show(x, y + if t > 0.45 { -h } else { h }) * hold
                }
                5 => show(x, y) * if (t * (3.0 + (c.c % 4) as f32)).fract() < 0.5 { 1.0 } else { 0.12 },
                6 => {
                    let z = (t * 2.2).clamp(0.12, 1.0);
                    let grow = 1.0 + (t - 0.6).max(0.0) * 4.0;
                    show(3.5 + (x - 3.5) / z / grow, 3.5 + (y - 3.5) / z / grow) * hold
                }
                7 => {
                    let w = (t * TAU * (1.0 + (c.c % 3) as f32)).cos();
                    let q = if w.abs() < 0.1 { 99.0 } else { 3.5 + (x - 3.5) / w };
                    show(q, y) * (0.4 + 0.6 * w.abs())
                }
                8 => {
                    let s = (t * TAU * 6.0).sin() * (1.0 - t) * (1.0 + 1.5 * k);
                    show(x - s.round(), y - ((t * TAU * 5.0).cos() * (1.0 - t)).round() * f32::from(c.c % 2)) * hold
                }
                9 => {
                    let line = t * 1.5 * 10.0 - 1.0;
                    let scan = if c.c & 1 == 0 { y } else { x };
                    let on = show(x, y);
                    (on * if scan < line { 0.65 * hold } else { 0.0 }).max(gauss(scan - line, 0.6) * if on > 0.0 { 1.0 } else { 0.35 })
                }
                10 => {
                    let q = if c.c & 1 == 0 { (x + y) / 14.0 } else { r };
                    show(x, y) * (0.18 + 0.82 * gauss((q - t * 2.0).rem_euclid(1.0) - 0.5, 0.2))
                }
                11 => {
                    // Om en om met een ander plaatje.
                    let swap = (t * (2.0 + (c.c % 3) as f32)) as i32 % 2 == 1;
                    if pix(if swap { other } else { me }, x, y) { 1.0 } else { 0.0 }
                }
                12 => {
                    let q = (t * 4.0).floor().min(3.0) as i32;
                    let (mut u, mut v) = (x, y);
                    for _ in 0..q {
                        (u, v) = (v, 7.0 - u);
                    }
                    show(u, v) * (1.0 - 0.5 * (t * 4.0).fract())
                }
                13 => {
                    // Eerst het negatief, dan het plaatje.
                    let on = show(x, y);
                    if t < 0.4 { (1.0 - on) * smooth((t * 3.5 - r) * 4.0) } else { on * hold }
                }
                14 => {
                    // Twee helften schuiven naar elkaar toe.
                    let s = (1.0 - (t * 2.0).min(1.0)).powi(2) * 8.0;
                    let top = if c.c & 1 == 0 { y < 3.5 } else { (y as i32).rem_euclid(2) == 0 };
                    show(if top { x + s } else { x - s }, y) * hold
                }
                _ => {
                    // Uit elkaar spatten.
                    let z = 1.0 + (t - 0.35).max(0.0) * 3.0;
                    let j = (t - 0.35).max(0.0) * 5.0;
                    show((x - at.0) / z + at.0 + (id - 0.5) * j, (y - at.1) / z + at.1 + (hash(seed, y as i32, x as i32) - 0.5) * j) * smooth(t / 0.06) * (1.0 - smooth((t - 0.4) / 0.55))
                }
            };
            // Aankleding: gloed eromheen, sterretjes, schaduw of een ring vanaf de pad.
            let extra = match c.sym {
                1 => 0.25 * gauss(r * 9.0 - t * 12.0, 1.0),
                2 => {
                    let near = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].iter().any(|(a, b)| pix(me, x + a, y + b));
                    if near && !pix(me, x, y) { 0.22 * hold * smooth(t * 3.0 - 0.5) } else { 0.0 }
                }
                3 => {
                    if hash(seed, (x * 9.0 + y) as i32, (t * 9.0) as i32) > 0.9 {
                        0.45 * hold
                    } else {
                        0.0
                    }
                }
                4 => (1.0 - show(x, y)) * 0.2 * hold,
                _ => 0.0,
            };
            if v.max(extra) > 0.004 {
                let d = (y / 7.0).clamp(0.0, 1.0);
                let u = if extra > v { 1.0 } else { tint(if c.map == 0 { 1 } else { c.map }, v, d, t, d, (x, y), (3.5, 3.5)) };
                out.put(f, i, v.max(extra), u);
            }
        }
    }
    out.finish(false)
}

// ---------------------------------------------------------------------------
// Simulaties en spelletjes
// ---------------------------------------------------------------------------

type Grid = [(f32, f32); 64];

fn sim(c: Code, at: (f32, f32)) -> Movie {
    let mut out = Canvas::new();
    let keep = [0.0, 0.25, 0.4, 0.5, 0.58, 0.64, 0.69, 0.73, 0.77, 0.8, 0.83, 0.85, 0.87, 0.89, 0.905, 0.92][usize::from(c.c)];
    let frames = sim_frames(c, at);
    for f in 0..FRAMES {
        out.trail(f, keep, 0.04);
        let t = f as f32 / (FRAMES - 1) as f32;
        for i in 0..CELLS {
            let p = cell_pos(i);
            let (img, n) = images(c.sym, p);
            for &(x, y) in &img[..n] {
                let (v, d) = frames[f][pad_index(x, y)];
                // Buiten de 8×8 zwakker.
                let v = if inside(i) { v } else { v * 0.6 };
                if v > 0.02 {
                    out.put(f, i, v, tint(c.map, v, d, t, d, p, at));
                }
            }
        }
    }
    out.finish(false)
}

fn sim_frames(c: Code, (px, py): (f32, f32)) -> Vec<Grid> {
    let (a, b) = (i32::from(c.a), i32::from(c.b));
    let m = i32::from(c.motion);
    let seed = (a * 16 + b + m * 256) as u32 + 100_000 * u32::from(c.kind);
    let start = pad_index(px, py);
    let empty: Grid = [(0.0, 0.0); 64];
    let mut out = vec![empty; FRAMES];
    let near = |i: usize| {
        let (x, y) = ((i % 8) as i32, (i / 8) as i32);
        [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().map(move |(dx, dy)| (x + dx, y + dy)).filter(|(x, y)| (0..8).contains(x) && (0..8).contains(y)).map(|(x, y)| (y * 8 + x) as usize)
    };
    match c.kind - SIMS {
        0 => {
            // Levende cellen: elk zaad een andere kolonie rond de pad.
            let (sx, sy) = ((start % 8) as i32, (start / 8) as i32);
            let mut g = [false; 64];
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let i = ((sy + dy).rem_euclid(8) * 8 + (sx + dx).rem_euclid(8)) as usize;
                    g[i] = hash(seed, dx, dy) > 0.5 || (dx == 0 && dy == 0);
                }
            }
            let mut age = [0.0f32; 64];
            for (f, o) in out.iter_mut().enumerate() {
                if f > 0 && f % 3 == 0 {
                    let old = g;
                    for (i, cell) in g.iter_mut().enumerate() {
                        let (x, y) = ((i % 8) as i32, (i / 8) as i32);
                        let n = (0..9).filter(|k| *k != 4).filter(|k| old[((y + k / 3 - 1).rem_euclid(8) * 8 + (x + k % 3 - 1).rem_euclid(8)) as usize]).count();
                        *cell = n == 3 || (old[i] && n == 2);
                        age[i] = if *cell { age[i] + 0.2 } else { 0.0 };
                    }
                }
                for i in 0..64 {
                    o[i] = (if g[i] { 1.0 } else { 0.0 }, age[i].min(1.0));
                }
            }
        }
        1 => {
            // Kleurstrijd: elke kleur eet de vorige op.
            let n = 4 + a % 4;
            let mut g: Vec<i32> = (0..64).map(|i| (hash(seed, i, 0) * n as f32) as i32 % n).collect();
            for (f, o) in out.iter_mut().enumerate() {
                if f % 3 == 2 {
                    let old = g.clone();
                    for i in 0..64 {
                        let next = (old[i] + 1) % n;
                        if near(i).any(|j| old[j] == next) {
                            g[i] = next;
                        }
                    }
                }
                let rise = smooth(f as f32 / 5.0);
                for i in 0..64 {
                    let u = g[i] as f32 / (n - 1) as f32;
                    o[i] = (if g[i] == 0 { 0.0 } else { (0.35 + 0.65 * u) * rise }, u);
                }
            }
        }
        2 => {
            // Vallende blokken die zich stapelen.
            let shapes: [[(i32, i32); 4]; 7] = [
                [(0, 0), (1, 0), (2, 0), (3, 0)],
                [(0, 0), (1, 0), (0, 1), (1, 1)],
                [(0, 0), (1, 0), (2, 0), (1, 1)],
                [(0, 0), (0, 1), (0, 2), (1, 2)],
                [(1, 0), (1, 1), (1, 2), (0, 2)],
                [(0, 0), (1, 0), (1, 1), (2, 1)],
                [(1, 0), (2, 0), (0, 1), (1, 1)],
            ];
            let mut stack = empty;
            let mut k = 0;
            let piece = |k: i32| {
                let s = shapes[(hash(seed, k, 1) * 6.99) as usize];
                let wide = s.iter().map(|p| p.0).max().unwrap_or(0);
                let x = if k == 0 { (start % 8) as i32 } else { (hash(seed, k, 2) * 8.0) as i32 }.clamp(0, 7 - wide);
                (s, x, 0, 0.1 + 0.9 * hash(seed, k, 3))
            };
            let mut p = piece(0);
            for o in &mut out {
                let hit = |s: &Grid, y: i32| p.0.iter().any(|(dx, dy)| y + dy > 7 || (y + dy >= 0 && s[((y + dy) * 8 + p.1 + dx) as usize].0 > 0.0));
                if hit(&stack, p.2 + 1) {
                    for (dx, dy) in p.0 {
                        if p.2 + dy >= 0 {
                            stack[((p.2 + dy) * 8 + p.1 + dx) as usize] = (0.7, p.3);
                        }
                    }
                    k += 1;
                    p = piece(k);
                } else {
                    p.2 += 1;
                }
                *o = stack;
                for (dx, dy) in p.0 {
                    if (0..8).contains(&(p.2 + dy)) {
                        o[((p.2 + dy) * 8 + p.1 + dx) as usize] = (1.0, p.3);
                    }
                }
            }
        }
        3 => {
            // Zand: korrels vallen vanaf de pad en vormen een hoop.
            let mut g = [0.0f32; 64];
            let sx = start % 8;
            for (f, o) in out.iter_mut().enumerate() {
                for y in (0..7).rev() {
                    for x in 0..8usize {
                        let i = y * 8 + x;
                        if g[i] == 0.0 {
                            continue;
                        }
                        let side = if hash(seed, f as i32, i as i32) > 0.5 { 1i32 } else { -1 };
                        let mut to = None;
                        for dx in [0, side, -side] {
                            let nx = x as i32 + dx;
                            if (0..8).contains(&nx) && g[(y + 1) * 8 + nx as usize] == 0.0 {
                                to = Some((y + 1) * 8 + nx as usize);
                                break;
                            }
                        }
                        if let Some(j) = to {
                            g[j] = g[i];
                            g[i] = 0.0;
                        }
                    }
                }
                if f < 40 && f as i32 % (1 + a % 3) == 0 {
                    let x = (sx as i32 + ((hash(seed, f as i32, 9) - 0.5) * (b % 6) as f32).round() as i32).clamp(0, 7) as usize;
                    g[x] = 0.1 + 0.9 * f as f32 / 40.0;
                }
                for i in 0..64 {
                    o[i] = (if g[i] > 0.0 { 1.0 } else { 0.0 }, g[i]);
                }
            }
        }
        4 => {
            // Slangenspel: op weg naar het volgende hapje.
            let mut body = vec![start];
            let mut k = 0;
            let mut food = (hash(seed, 0, 1) * 63.9) as usize;
            for (f, o) in out.iter_mut().enumerate() {
                if f % 2 == 0 {
                    let (hx, hy) = ((body[0] % 8) as i32, (body[0] / 8) as i32);
                    let (gx, gy) = ((food % 8) as i32, (food / 8) as i32);
                    let wide = if m & 1 == 0 { (gx - hx).abs() >= (gy - hy).abs() } else { gx != hx };
                    let (nx, ny) = if wide && gx != hx { (hx + (gx - hx).signum(), hy) } else { (hx, hy + (gy - hy).signum()) };
                    let head = (ny * 8 + nx) as usize;
                    body.insert(0, head);
                    if head == food {
                        k += 1;
                        food = (hash(seed, k, 1) * 63.9) as usize;
                    }
                    body.truncate(3 + k as usize * 2 + (a % 4) as usize);
                }
                o[food] = (0.5 + 0.5 * ((f / 3) % 2) as f32, 1.0);
                let n = body.len() as f32;
                for (j, i) in body.iter().enumerate().rev() {
                    o[*i] = (1.0 - 0.6 * j as f32 / n, j as f32 / n * 0.8);
                }
            }
        }
        5 => {
            // Ruimteschip schiet blokjes weg.
            let mut foes = [false; 32];
            for (i, e) in foes.iter_mut().enumerate() {
                *e = match a % 4 {
                    0 => i / 8 < 3 && (i % 8 + i / 8) % 2 == 0,
                    1 => i / 8 < 2,
                    2 => i / 8 < 3 && i % 8 > 0 && i % 8 < 7,
                    _ => hash(seed, i as i32, 1) > 0.5 && i / 8 < 3,
                };
            }
            let mut shots: Vec<(i32, i32)> = Vec::new();
            let mut ship = (start % 8) as i32;
            for (f, o) in out.iter_mut().enumerate() {
                let f = f as i32;
                let goal = (hash(seed, f / 5, 2) * 7.99) as i32;
                ship += (goal - ship).signum();
                if f % (2 + b % 3) == 0 {
                    shots.push((ship, 6));
                }
                for s in &mut shots {
                    s.1 -= 1;
                    if (0..4).contains(&s.1) && foes[(s.1 * 8 + s.0) as usize] {
                        foes[(s.1 * 8 + s.0) as usize] = false;
                        o[(s.1 * 8 + s.0) as usize] = (1.0, 0.0);
                        s.1 = -9;
                    }
                }
                shots.retain(|s| s.1 >= 0);
                for (i, e) in foes.iter().enumerate() {
                    if *e {
                        o[i] = (0.55 + 0.3 * ((f / 4 + i as i32) % 2) as f32, 0.75 + 0.25 * (i / 8) as f32 / 3.0);
                    }
                }
                for s in &shots {
                    o[(s.1 * 8 + s.0) as usize] = (1.0, 0.1);
                }
                for dx in -1..=1 {
                    if (0..8).contains(&(ship + dx)) {
                        o[(56 + ship + dx) as usize] = (1.0, 0.45);
                    }
                }
                o[(48 + ship) as usize] = (0.8, 0.45);
            }
        }
        6 => {
            // Kristal: groeit grillig vanaf de pad.
            let mut born = [f32::INFINITY; 64];
            born[start] = 0.0;
            for (f, o) in out.iter_mut().enumerate() {
                let now = f as f32;
                if f > 0 && f < 34 {
                    let old = born;
                    for i in 0..64 {
                        if born[i].is_infinite() {
                            let n = near(i).filter(|j| old[*j].is_finite()).count();
                            let lonely = if a & 1 == 0 { n == 1 } else { n >= 1 };
                            if lonely && hash(seed, i as i32, f as i32) < 0.10 + 0.025 * b as f32 {
                                born[i] = now;
                            }
                        }
                    }
                }
                for i in 0..64 {
                    if born[i].is_finite() {
                        let age = (now - born[i]) / 14.0;
                        o[i] = ((1.0 - age * 0.6).max(0.35), (born[i] / 34.0).min(1.0));
                    }
                }
            }
        }
        7 => {
            // Mier die pads omzet en steeds afslaat.
            let mut g = [false; 64];
            let (mut x, mut y) = ((start % 8) as i32, (start / 8) as i32);
            let mut d = (a % 4) as usize;
            for o in &mut out {
                for _ in 0..1 + b % 4 {
                    let i = (y * 8 + x) as usize;
                    d = (d + if g[i] == (m & 1 == 0) { 1 } else { 3 }) % 4;
                    g[i] = !g[i];
                    let (dx, dy) = [(1, 0), (0, 1), (-1, 0), (0, -1)][d];
                    let hop = 1 + (m / 2) % 3;
                    x = (x + dx * hop).rem_euclid(8);
                    y = (y + dy * hop).rem_euclid(8);
                }
                for i in 0..64 {
                    o[i] = (if g[i] { 0.6 } else { 0.0 }, 0.7);
                }
                o[(y * 8 + x) as usize] = (1.0, 0.0);
            }
        }
        8 => {
            // Celregels: elke nieuwe rij volgt uit de vorige en schuift door.
            let rule = [30, 90, 110, 150, 18, 45, 73, 105, 54, 60, 22, 126, 182, 146, 26, 94][a as usize];
            let mut rows: Vec<u8> = vec![1 << (start % 8) | (b as u8).wrapping_mul(17) & if b > 7 { 0xFF } else { 0 }];
            for _ in 0..40 {
                let r = rows[rows.len() - 1];
                let mut n = 0u8;
                for x in 0..8u32 {
                    let bit = |k: u32| u32::from(r >> (k % 8) & 1);
                    let i = bit(x + 1) << 2 | bit(x) << 1 | bit(x + 7);
                    n |= ((rule >> i & 1) as u8) << x;
                }
                rows.push(n);
            }
            for (f, o) in out.iter_mut().enumerate() {
                let head = f / 2;
                for y in 0..8 {
                    for x in 0..8 {
                        if head >= y && rows[head - y] >> x & 1 == 1 {
                            let i = match m % 4 {
                                0 => y * 8 + x,
                                1 => (7 - y) * 8 + x,
                                2 => x * 8 + y,
                                _ => x * 8 + 7 - y,
                            };
                            o[i] = (1.0 - 0.09 * y as f32, y as f32 / 7.0);
                        }
                    }
                }
            }
        }
        9 => {
            // Bosbrand: vuur springt over, laat gloeiende as achter.
            let mut lit = [f32::INFINITY; 64];
            lit[start] = 0.0;
            for (f, o) in out.iter_mut().enumerate() {
                let now = f as f32;
                let old = lit;
                for i in 0..64 {
                    if lit[i].is_infinite() && near(i).any(|j| old[j].is_finite() && now - old[j] < 6.0 && hash(seed, i as i32 * 64 + j as i32, f as i32) < 0.16 + 0.02 * a as f32) {
                        lit[i] = now;
                    }
                }
                for i in 0..64 {
                    let age = now - lit[i];
                    if age >= 0.0 {
                        let burn = (1.0 - age / (8.0 + b as f32)).max(0.0);
                        let flick = 0.7 + 0.3 * hash(seed, i as i32, f as i32 / 2);
                        o[i] = (burn * flick, 1.0 - burn);
                    }
                }
            }
        }
        10 => {
            // Sorteren: acht staven komen op volgorde.
            let mut h: Vec<i32> = (1..=8).collect();
            for i in (1..8).rev() {
                h.swap(i, (hash(seed, i as i32, 4) * (i + 1) as f32) as usize % (i + 1));
            }
            let (mut i, mut pass) = (0usize, 0usize);
            for o in &mut out {
                let mut hot = [false; 8];
                for _ in 0..1 {
                    if pass < 7 {
                        // Zoek de volgende twee die nog verkeerd om staan.
                        while pass < 7 && h[i] <= h[i + 1] {
                            i += 1;
                            if i >= 7 - pass {
                                i = 0;
                                pass += 1;
                            }
                        }
                        if pass < 7 {
                            h.swap(i, i + 1);
                            hot[i] = true;
                            hot[i + 1] = true;
                            i += 1;
                            if i >= 7 - pass {
                                i = 0;
                                pass += 1;
                            }
                        }
                    }
                }
                for x in 0..8 {
                    for y in 0..h[x] as usize {
                        let k = match m % 4 {
                            0 => (7 - y) * 8 + x,
                            1 => y * 8 + x,
                            2 => x * 8 + y,
                            _ => x * 8 + 7 - y,
                        };
                        o[k] = (if hot[x] { 1.0 } else { 0.55 }, if hot[x] { 0.0 } else { h[x] as f32 / 8.0 });
                    }
                }
            }
        }
        11 => {
            // Rimpelbad: echte golven die tegen de rand terugkaatsen.
            const N: usize = 16;
            let mut now = [[0.0f32; N]; N];
            let mut old = now;
            let drops = 1 + a % 4;
            for (f, o) in out.iter_mut().enumerate() {
                for d in 0..drops {
                    if f as i32 == d * (6 + b % 6) {
                        let (x, y) = if d == 0 { (start % 8, start / 8) } else { ((hash(seed, d, 1) * 7.9) as usize, (hash(seed, d, 2) * 7.9) as usize) };
                        for k in 0..4 {
                            now[y * 2 + k / 2][x * 2 + k % 2] += 2.4;
                        }
                    }
                }
                for _ in 0..1 {
                    let mut next = now;
                    for y in 0..N {
                        for x in 0..N {
                            let g = |dx: i32, dy: i32| now[(y as i32 + dy).clamp(0, N as i32 - 1) as usize][(x as i32 + dx).clamp(0, N as i32 - 1) as usize];
                            let lap = g(1, 0) + g(-1, 0) + g(0, 1) + g(0, -1) - 4.0 * now[y][x];
                            next[y][x] = (2.0 * now[y][x] - old[y][x] + 0.34 * lap) * 0.975;
                        }
                    }
                    old = now;
                    now = next;
                }
                for i in 0..64 {
                    let (x, y) = (i % 8 * 2, i / 8 * 2);
                    let h = (now[y][x] + now[y][x + 1] + now[y + 1][x] + now[y + 1][x + 1]) / 4.0;
                    let v = if m & 1 == 0 { h.abs() } else { h.max(0.0) };
                    o[i] = (smooth(v * 1.6 - 0.2), if h > 0.0 { 0.15 } else { 0.9 });
                }
            }
        }
        12 => {
            // Veroveren: twee (of meer) kampen vullen het bord, met een felle grens.
            let camps = 2 + (a % 3) as usize;
            let mut own = [usize::MAX; 64];
            let mut when = [0.0f32; 64];
            for k in 0..camps {
                let i = if k == 0 {
                    start
                } else if k == 1 {
                    63 - start
                } else {
                    (hash(seed, k as i32, 1) * 63.9) as usize
                };
                own[i] = k;
            }
            for (f, o) in out.iter_mut().enumerate() {
                let old = own;
                for i in 0..64 {
                    let mut grab = None;
                    for j in near(i) {
                        let free = old[i] == usize::MAX;
                        let odds = if free { 0.25 + 0.02 * b as f32 } else { 0.04 };
                        if old[j] != usize::MAX && old[j] != old[i] && hash(seed, (i * 64 + j) as i32, f as i32) < odds {
                            grab = Some(old[j]);
                        }
                    }
                    if let Some(g) = grab {
                        own[i] = g;
                        when[i] = f as f32;
                    }
                }
                for i in 0..64 {
                    if own[i] != usize::MAX {
                        let border = near(i).any(|j| own[j] != own[i]);
                        let fresh = (1.0 - (f as f32 - when[i]) / 8.0).max(0.0);
                        o[i] = (if border { 1.0 } else { 0.3 + 0.5 * fresh }, own[i] as f32 / (camps - 1) as f32);
                    }
                }
            }
        }
        _ => {
            // Lichtknoppen: elke stap zet een plusje pads om, beginnend bij de pad.
            let mut g = [0u8; 64];
            let mut i = start;
            for (f, o) in out.iter_mut().enumerate() {
                if f % (3 + (b % 3) as usize) == 0 && f < 42 {
                    g[i] ^= 1;
                    for j in near(i) {
                        g[j] ^= 1;
                    }
                    let k = (f / 3) as i32;
                    i = match a % 4 {
                        0 => (hash(seed, k, 1) * 63.9) as usize,
                        1 => (i + 9) % 64,
                        2 => (i + 7 + (m % 3) as usize * 8) % 64,
                        _ => ((i / 8) * 8 + (i % 8 + 3) % 8 + 8 * (m % 2) as usize) % 64,
                    };
                }
                for (j, v) in g.iter().enumerate() {
                    o[j] = (f32::from(*v), ((j % 8) + (j / 8)) as f32 / 14.0);
                }
            }
        }
    }
    out
}
