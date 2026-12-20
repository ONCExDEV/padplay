//! Kiest de ingebouwde presets en schrijft ze naar `src/lights/presets.bin`.
//!
//! Bouwen en draaien (geen andere pakketten nodig):
//!   rustc -O --edition 2024 tools/presets/main.rs -o target/presets.exe && target/presets.exe
//!
//! Er worden heel veel patronen geprobeerd. Van elk patroon kijken we hoe het licht over de pads
//! beweegt, los van de kleur en de snelheid. Een patroon komt alleen in de lijst als het genoeg
//! verschilt van alles wat er al in staat.

#[allow(dead_code)]
#[path = "../../src/lights/pattern.rs"]
mod pattern;
#[path = "../../src/lights/sprites.rs"]
mod sprites;

use pattern::{Code, Family};
use std::collections::HashMap;

const WANT: usize = 10_000;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u32) -> u8 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % u64::from(n)) as u8
    }
}

/// Tijdvakken waarin een patroon vergeleken wordt.
const BINS: usize = 8;
const DIMS: usize = (BINS + 4) * 64;

/// Het lichtverloop als punt op een bol: hoe dichter bij 1 het inproduct, hoe meer twee patronen lijken.
/// Het getal ervoor zegt hoe onrustig het beeld is (losse pads door elkaar in plaats van een vorm).
/// Een fout = niet mooi genoeg (te donker, te druk, te laat, staat stil).
fn look(code: u32) -> Result<(f32, Vec<f32>), &'static str> {
    let c = Code::unpack(code);
    let mut out = vec![0.0f32; DIMS];
    let mut base = 0;
    let (mut edges, mut light) = (0.0f32, 0.0f32);
    for (origin, bins) in [((2.0, 5.0), BINS), ((6.0, 1.0), 4)] {
        let m = pattern::movie(code, origin);
        let steps = bins * 4;
        let mut lit_time = [0.0f32; 64];
        let (mut start, mut flicker, mut peak, mut dark) = (0.0f32, 0.0f32, 0.0f32, 0);
        let mut last = [0.0f32; 64];
        for s in 0..steps {
            let t = (s as f32 + 0.5) / steps as f32;
            let mut sum = 0.0;
            for i in 0..64 {
                let (v, _) = m.at((i % 8) as f32, (i / 8) as f32, t);
                out[base + s / 4 * 64 + i] += v;
                sum += v;
                lit_time[i] += v / steps as f32;
                if s > 0 {
                    flicker += (v - last[i]).abs() / 64.0;
                }
                last[i] = v;
            }
            for i in 0..64 {
                if i % 8 < 7 {
                    edges += (last[i] - last[i + 1]).abs();
                }
                if i < 56 {
                    edges += (last[i] - last[i + 8]).abs();
                }
            }
            light += sum;
            if t < 0.14 {
                start = start.max(sum);
            }
            peak = peak.max(sum);
            if sum < 0.6 && t > 0.15 && t < 0.75 {
                dark += 1;
            }
        }
        let total: f32 = lit_time.iter().sum();
        let used = lit_time.iter().filter(|v| **v > 0.04).count();
        // Genoeg pads doen mee, er brandt snel iets, niet alles tegelijk aan, geen geknipper.
        for (bad, why) in [
            (used < 10, "te klein"),
            (start < 0.5, "te laat"),
            (total < 1.6 || peak < 2.5, "te donker"),
            (total > if c.family() == Family::Flow { 44.0 } else { 40.0 }, "te vol"),
            (dark > steps / 5, "valt stil"),
            (
                flicker / steps as f32
                    > match c.family() {
                        Family::Sim => 0.16,
                        Family::Flow => 0.25,
                        _ => 0.2,
                    },
                "knippert",
            ),
            (flicker < 0.5, "staat stil"),
        ] {
            if bad {
                return Err(why);
            }
        }
        base += bins * 64;
    }
    // Iets uitvegen over de buren: één pad opzij is nog bijna hetzelfde beeld.
    let mut soft = vec![0.0f32; DIMS];
    for b in 0..DIMS / 64 {
        for i in 0..64 {
            let (x, y) = ((i % 8) as i32, (i / 8) as i32);
            let (mut s, mut w) = (0.0, 0.0);
            for (dx, dy, k) in [(0, 0, 1.0), (1, 0, 0.35), (-1, 0, 0.35), (0, 1, 0.35), (0, -1, 0.35)] {
                if (0..8).contains(&(x + dx)) && (0..8).contains(&(y + dy)) {
                    s += out[b * 64 + ((y + dy) * 8 + x + dx) as usize] * k;
                    w += k;
                }
            }
            soft[b * 64 + i] = s / w;
        }
    }
    // Gemiddelde eraf: het gaat om waar en wanneer het lichter is dan de rest.
    let mean = soft.iter().sum::<f32>() / DIMS as f32;
    soft.iter_mut().for_each(|v| *v -= mean);
    let len = soft.iter().map(|v| v * v).sum::<f32>().sqrt();
    if len < 1e-3 {
        return Err("egaal");
    }
    soft.iter_mut().for_each(|v| *v /= len);
    Ok((edges / light.max(1.0), soft))
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.chunks_exact(16)
        .zip(b.chunks_exact(16))
        .map(|(x, y)| {
            let mut s = 0.0;
            for i in 0..16 {
                s += x[i] * y[i];
            }
            s
        })
        .sum()
}

fn candidates() -> Vec<u32> {
    let mut rng = Rng(20_261_220);
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for kind in pattern::all_kinds() {
        let family = Code { kind, a: 0, b: 0, c: 0, motion: 0, sym: 0, map: 0, place: 0 }.family();
        let tries = match family {
            Family::Picture => 260,
            Family::Lines => 700,
            _ => 500,
        };
        for _ in 0..tries {
            let sym = match rng.below(10) {
                0..=3 => 0,
                n => (n - 3) % 8,
            };
            let c = Code {
                kind,
                a: rng.below(16),
                b: rng.below(16),
                c: rng.below(16),
                motion: rng.below(16),
                sym: if family == Family::Picture {
                    [0, 0, 0, 0, 1, 2, 2, 3, 4][usize::from(rng.below(9))]
                } else if sym == 7 && rng.below(2) == 0 {
                    0
                } else {
                    sym
                },
                map: if family == Family::Picture { [1, 1, 2, 3, 5, 7][usize::from(rng.below(6))] } else { [0, 0, 0, 1, 1, 2, 3, 3, 4, 5, 5, 6, 7, 7][usize::from(rng.below(14))] },
                place: [0, 0, 0, 0, 0, 1, 2, 3][usize::from(rng.below(8))],
            };
            if seen.insert(c.pack() & !(7 << 27)) {
                out.push(c.pack());
            }
        }
    }
    out
}

fn main() {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).max(1));
    let codes = candidates();
    let looks: Vec<(u32, Result<(f32, Vec<f32>), &'static str>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = codes.chunks(codes.len().div_ceil(cores)).map(|part| s.spawn(move || part.iter().map(|c| (*c, look(*c))).collect::<Vec<_>>())).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    let mut reasons: HashMap<(u8, &str), usize> = HashMap::new();
    let mut good: Vec<(u32, Vec<f32>)> = Vec::new();
    let mut rough: HashMap<u32, f32> = HashMap::new();
    for (c, l) in looks {
        match l {
            // Echte ruis valt af; een beetje onrust telt alleen mee in de volgorde.
            Ok((e, _)) if e > 2.9 => *reasons.entry((c as u8, "ruis")).or_default() += 1,
            Ok((e, l)) => {
                rough.insert(c, e);
                good.push((c, l));
            }
            Err(why) => *reasons.entry((c as u8, why)).or_default() += 1,
        }
    }
    let mut per_kind: HashMap<u8, usize> = HashMap::new();
    good.iter().for_each(|g| *per_kind.entry(g.0 as u8).or_default() += 1);
    println!("{} geprobeerd, {} bruikbaar, {} soorten", codes.len(), good.len(), per_kind.len());
    for k in pattern::all_kinds() {
        let n = per_kind.get(&k).copied().unwrap_or(0);
        if n < 60 {
            println!("  weinig: {k} {} {n} {:?}", pattern::kind_name(k), reasons.iter().filter(|r| r.0.0 == k).map(|r| (r.0.1, r.1)).collect::<Vec<_>>());
        }
    }
    // Om de beurt uit elke soort kiezen, steeds het patroon dat het meest afwijkt van alles wat er al is.
    good.sort_by_key(|g| g.0 as u8);
    let n = good.len();
    let mut near = vec![-1.0f32; n];
    let mut left: HashMap<u8, Vec<usize>> = HashMap::new();
    for (i, g) in good.iter().enumerate() {
        left.entry(g.0 as u8).or_default().push(i);
    }
    let kinds: Vec<u8> = pattern::all_kinds().filter(|k| left.contains_key(k)).collect();
    let strict: f32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0.72);
    // Hetzelfde plaatje met een andere beweging lijkt in getallen meer op elkaar dan voor het oog.
    let limit_of = |i: usize| if Code::unpack(good[i].0).family() == Family::Picture { strict + 0.14 } else { strict };
    let score: Vec<f32> = good.iter().map(|g| 0.3 * rough[&g.0]).collect();
    let mut picked: Vec<usize> = Vec::new();
    let mut worst = -1.0f32;
    'all: loop {
        // Eén ronde: uit elke soort het beste, en dan pas de afstanden bijwerken.
        let mut round = Vec::new();
        for k in &kinds {
            let list = left.get_mut(k).unwrap();
            list.retain(|i| near[*i] < limit_of(*i));
            let Some((at, &i)) = list.iter().enumerate().min_by(|a, b| (near[*a.1] + score[*a.1]).total_cmp(&(near[*b.1] + score[*b.1]))) else { continue };
            // Ook binnen deze ronde niet te veel op elkaar lijken.
            if round.iter().any(|j: &usize| dot(&good[i].1, &good[*j].1) >= limit_of(i)) {
                continue;
            }
            worst = worst.max(near[i]);
            list.swap_remove(at);
            round.push(i);
            if picked.len() + round.len() >= WANT {
                picked.extend(&round);
                break 'all;
            }
        }
        if round.is_empty() {
            break;
        }
        let good = &good;
        std::thread::scope(|s| {
            for (c, part) in near.chunks_mut(n.div_ceil(cores)).enumerate() {
                let (round, limit_of) = (&round, &limit_of);
                let from = c * n.div_ceil(cores);
                s.spawn(move || {
                    for (k, v) in part.iter_mut().enumerate() {
                        if *v >= limit_of(from + k) {
                            continue;
                        }
                        for j in round {
                            *v = v.max(dot(&good[from + k].1, &good[*j].1));
                        }
                    }
                });
            }
        });
        picked.extend(&round);
    }
    println!("{} gekozen, grootste gelijkenis {worst:.3} (grens {strict}, plaatjes {:.2})", picked.len(), strict + 0.14);
    let mut count: HashMap<u8, usize> = HashMap::new();
    picked.iter().for_each(|i| *count.entry(good[*i].0 as u8).or_default() += 1);
    let mut list: Vec<_> = count.into_iter().collect();
    list.sort_by_key(|k| k.1);
    println!("minst: {:?}", list.iter().take(12).map(|k| (pattern::kind_name(k.0), k.1)).collect::<Vec<_>>());
    println!("meest: {:?}", list.iter().rev().take(12).map(|k| (pattern::kind_name(k.0), k.1)).collect::<Vec<_>>());
    let bytes: Vec<u8> = picked.iter().flat_map(|i| good[*i].0.to_le_bytes()).collect();
    let to = std::env::args().nth(2).unwrap_or_else(|| "src/lights/presets.bin".into());
    std::fs::write(&to, bytes).unwrap();
}
