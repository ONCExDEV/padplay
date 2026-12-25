//! Elke drumklap van een liedje als eigen stukje geluid. Wat jij speelt gaat precies als dat stukje uit het
//! liedje, en je pad speelt datzelfde stukje terug: op tijd gespeeld klinkt alles dus als het origineel.

use super::stems::{DrumHit, DrumKind};
use crate::audio::SongBuffer;
use crate::audio::engine::edge;
use rustfft::{FftPlanner, num_complex::Complex32};

/// Zachter dan dit is een gevonden klap meestal een restje van iets anders.
pub const CLEAR: f32 = 0.12;
/// Zo lang (s) hoort het geluid hooguit bij een klap; wat daarna nog klinkt blijft in het liedje.
const LONGEST: f64 = 1.5;

#[derive(Clone)]
pub struct Pieces {
    /// Het geluid per soort, in de volgorde van `DrumKind`.
    pub kit: [SongBuffer; 4],
    /// Van waar tot waar (frames) elke klap klinkt, in de volgorde van de gevonden klappen.
    cuts: Vec<(usize, usize)>,
    rate: u32,
}

/// Wat er uit het liedje gaat omdat jij het speelt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gone {
    /// Losse klappen (index in de gevonden klappen).
    pub hits: Vec<usize>,
    /// Een hele soort, van waar tot waar (s): ook wat er niet als klap herkend is.
    pub whole: Vec<(DrumKind, f64, f64)>,
}

impl Gone {
    /// Is deze soort hier helemaal uit het liedje?
    pub fn all_of(&self, kind: DrumKind, t: f64) -> bool {
        self.whole.iter().any(|(k, a, b)| *k == kind && t >= *a && t < *b)
    }
}

impl Pieces {
    pub fn new(kit: [SongBuffer; 4], hits: &[DrumHit], rate: u32) -> Self {
        let mut cuts = vec![(0, 0); hits.len()];
        for kind in DrumKind::ALL {
            let buf = &kit[kind.index()];
            let mine: Vec<usize> = (0..hits.len()).filter(|i| hits[*i].kind == kind).collect();
            let mut from = 0;
            for i in &mine {
                from = begins(buf, hits[*i].time, rate).max(from);
                cuts[*i].0 = from;
            }
            for (n, i) in mine.iter().enumerate() {
                let next = mine.get(n + 1).map_or(usize::MAX, |j| cuts[*j].0);
                cuts[*i].1 = next.min(cuts[*i].0 + (LONGEST * f64::from(rate)) as usize).min(buf.len() / 2).max(cuts[*i].0);
            }
        }
        Self { kit, cuts, rate }
    }

    /// Van waar tot waar (frames) klap `i` op het spoor van zijn soort klinkt.
    pub fn cut(&self, i: usize) -> (usize, usize) {
        self.cuts.get(i).copied().unwrap_or_default()
    }

    /// `song` zonder deze klappen (index in de gevonden klappen).
    pub fn without(&self, song: &[f32], hits: &[DrumHit], gone: &Gone) -> Vec<f32> {
        let mut out = song.to_vec();
        let at = |t: f64| (t.max(0.0) * f64::from(self.rate)) as usize;
        for &(kind, a, b) in &gone.whole {
            let own = &self.kit[kind.index()];
            let (a, b) = (at(a), at(b).min(own.len().min(out.len()) / 2));
            let (Some(own), Some(out)) = (own.get(a * 2..b * 2), out.get_mut(a * 2..b * 2)) else { continue };
            for (f, (o, k)) in out.as_chunks_mut::<2>().0.iter_mut().zip(own.as_chunks::<2>().0).enumerate() {
                let g = edge(f, b - a, self.rate);
                o[0] -= k[0] * g;
                o[1] -= k[1] * g;
            }
        }
        for &i in gone.hits.iter().filter(|i| hits.get(**i).is_none_or(|h| !gone.all_of(h.kind, h.time))) {
            let (Some(h), (a, b)) = (hits.get(i), self.cut(i)) else { continue };
            let own = self.kit[h.kind.index()].get(a * 2..b * 2).unwrap_or_default().as_chunks::<2>().0;
            let Some(out) = out.get_mut(a * 2..) else { continue };
            for (f, (o, k)) in out.as_chunks_mut::<2>().0.iter_mut().zip(own).enumerate() {
                let g = edge(f, b - a, self.rate);
                o[0] -= k[0] * g;
                o[1] -= k[1] * g;
            }
        }
        out
    }
}

/// De duidelijke klap van deze soort die het dichtst bij `t` ligt, hooguit `far` seconden ernaast.
pub fn nearest(hits: &[DrumHit], kind: DrumKind, t: f64, far: f64, ok: impl Fn(usize) -> bool) -> Option<usize> {
    let from = hits.partition_point(|h| h.time < t - far);
    (from..hits.len())
        .take_while(|i| hits[*i].time <= t + far)
        .filter(|i| hits[*i].kind == kind && hits[*i].strength > CLEAR && ok(*i))
        .min_by(|a, b| (hits[*a].time - t).abs().total_cmp(&(hits[*b].time - t).abs()))
}

/// Waar het geluid van de klap op `t` begint: net voor de tik, zodat je pad meteen klinkt en er niets van
/// de tik in het liedje achterblijft.
fn begins(buf: &[f32], t: f64, rate: u32) -> usize {
    let ms = |n: f64| (n * f64::from(rate) / 1000.0) as usize;
    let at = (t.max(0.0) * f64::from(rate)) as usize;
    let first = at.saturating_sub(ms(12.0));
    let loud = |i: usize| buf.get(i * 2..i * 2 + 2).map_or(0.0, |f| f[0].abs().max(f[1].abs()));
    let top = |a: usize, b: usize| (a..b).map(loud).fold(0.0f32, f32::max);
    // Wat van de vorige klap nog naklinkt is het begin niet.
    let quiet = (top(first, at + ms(30.0)) * 0.05).max(top(first, first + ms(2.0)) * 1.2);
    let tick = (first..at + ms(8.0)).find(|i| loud(*i) > quiet).unwrap_or(at.saturating_sub(ms(5.0)));
    tick.saturating_sub(ms(3.0)).clamp(first, at.saturating_sub(ms(1.0)).max(first))
}

/// Zijn kick, snare en hi-hat niet met de AI gesplitst, dan verdeelt dit het drumspoor zo goed mogelijk:
/// rond elke klap krijgt zijn soort het deel van het geluid waar hij klinkt (een kick laag, een hi-hat hoog).
/// Samen zijn ze nooit meer dan het drumspoor zelf.
pub fn by_band(drums: &[f32], hits: &[DrumHit], rate: u32) -> [Vec<f32>; 4] {
    let frames = drums.len() / 2;
    let mut out: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; drums.len()]);
    let n = if rate > 60_000 { 4096 } else { 2048 };
    let hop = n / 4;
    let hz = rate as f32 / n as f32;
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    // Vier vensters over elkaar tellen in het kwadraat op tot anderhalf.
    let scale = 1.0 / (1.5 * n as f32);
    let mut planner = FftPlanner::<f32>::new();
    let (fft, ifft) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let half = n as f64 / 2.0 / f64::from(rate);
    let mut spectrum = vec![Complex32::default(); n];
    let mut part = spectrum.clone();
    let mut share = [vec![0.0f32; n / 2 + 1], vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1]];
    let mut first = 0;
    for f in 0..frames.div_ceil(hop) + 1 {
        let s0 = (f * hop) as isize - (n / 2) as isize;
        let t = (f * hop) as f64 / f64::from(rate);
        while first < hits.len() && hits[first].time < t - 0.6 {
            first += 1;
        }
        share.iter_mut().for_each(|s| s.fill(0.0));
        let mut sounds = [false; 4];
        for h in hits[first..].iter().take_while(|h| h.time <= t + half) {
            let (dt, k) = (t - h.time, h.kind.index());
            // De harde tik van het begin klinkt over alles heen, tenzij er precies tegelijk iets anders klinkt.
            let i = hits.partition_point(|o| o.time < h.time - 0.03);
            let alone = !hits[i..].iter().take_while(|o| o.time <= h.time + 0.03).any(|o| o.kind != h.kind);
            let body = (1.0 - (dt - h.kind.length()) / 0.08).clamp(0.0, 1.0) as f32;
            let tick = if alone { (1.0 - (dt - 0.03) / 0.04).clamp(0.0, 1.0) as f32 } else { 0.0 };
            if body.max(tick) <= 0.0 {
                continue;
            }
            sounds[k] = true;
            let (lo, hi) = h.kind.band();
            for (b, g) in share[k].iter_mut().enumerate() {
                let fr = b as f32 * hz;
                *g = g.max(if fr >= lo && fr <= hi { body.max(tick) } else { tick });
            }
        }
        if sounds == [false; 4] {
            continue;
        }
        // Links en rechts in één keer: de versterking is voor beide gelijk.
        for (i, b) in spectrum.iter_mut().enumerate() {
            let at = s0 + i as isize;
            *b = if at >= 0 && (at as usize) < frames { Complex32::new(drums[at as usize * 2] * window[i], drums[at as usize * 2 + 1] * window[i]) } else { Complex32::default() };
        }
        fft.process(&mut spectrum);
        let total: Vec<f32> = (0..=n / 2).map(|b| share.iter().map(|s| s[b]).sum::<f32>().max(1.0)).collect();
        for k in (0..4).filter(|k| sounds[*k]) {
            for (b, (p, s)) in part.iter_mut().zip(&spectrum).enumerate() {
                let b = b.min(n - b);
                *p = *s * (share[k][b] / total[b]);
            }
            ifft.process(&mut part);
            for (i, p) in part.iter().enumerate() {
                let at = s0 + i as isize;
                if at >= 0 && (at as usize) < frames {
                    let at = at as usize * 2;
                    out[k][at] += p.re * scale * window[i];
                    out[k][at + 1] += p.im * scale * window[i];
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::engine::{GROUP_DRUM, MixCore, OfflineEvent, PlayOpts, SLOT_KIT, SLOT_MELODY, render_offline};

    const RATE: u32 = 44_100;

    fn only(hits: &[usize]) -> Gone {
        Gone { hits: hits.to_vec(), ..Gone::default() }
    }

    #[test]
    fn a_whole_drum_leaves_the_song_also_where_no_hit_was_found() {
        let (song, kit, mut hits) = song();
        // De tweede kick is niet herkend.
        hits.retain(|h| h.kind != DrumKind::Kick || h.time < 0.9);
        let want: Vec<f32> = song.iter().zip(&kit[0]).map(|(s, k)| s - k).collect();
        let p = Pieces::new(kit.map(SongBuffer::new), &hits, RATE);
        let gone = |a: f64, b: f64| p.without(&song, &hits, &Gone { hits: vec![0], whole: vec![(DrumKind::Kick, a, b)] });
        assert!(worst(&gone(0.0, f64::INFINITY), &want) < 1e-5);
        let half = 0.9 * f64::from(RATE);
        let part = gone(0.0, 0.9);
        assert!(worst(&part[..(half as usize - 500) * 2], &want) < 1e-5);
        assert_eq!(part[half as usize * 2..], song[half as usize * 2..], "buiten jouw stuk speelt het liedje zelf");
    }

    /// Een liedje van een toon met kicks op 0,5 en 1,0 s (de tweede zachter) en hi-hats ertussen.
    fn song() -> (Vec<f32>, [Vec<f32>; 4], Vec<DrumHit>) {
        let n = RATE as usize * 2;
        let mut kit: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; n * 2]);
        let mut hits = Vec::new();
        for (kind, t, hz, long, g) in
            [(DrumKind::Kick, 0.5, 60.0, 0.12, 0.6f32), (DrumKind::HiHat, 0.5, 9000.0, 0.03, 0.1), (DrumKind::HiHat, 0.75, 9000.0, 0.03, 0.1), (DrumKind::Kick, 1.0, 90.0, 0.1, 0.3)]
        {
            hits.push(DrumHit { time: t, kind, strength: 1.0, centroid: hz });
            for i in 0..RATE as usize / 2 {
                let s = i as f32 / RATE as f32;
                let v = g * (-s / long).exp() * (std::f32::consts::TAU * hz * s).cos();
                let at = ((t * f64::from(RATE)) as usize + i) * 2;
                kit[kind.index()][at] += v;
                kit[kind.index()][at + 1] += v;
            }
        }
        let tone = |i: usize| 0.1 * ((i / 2) as f32 * 0.05).sin();
        ((0..n * 2).map(|i| tone(i) + kit.iter().map(|k| k[i]).sum::<f32>()).collect(), kit, hits)
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn an_edge_is_exactly_what_the_player_does() {
        let mut c = MixCore::new(RATE);
        c.volume = 1.0;
        c.set_buffer(SLOT_KIT, Some(SongBuffer::new(vec![0.5; 4000])));
        c.play(PlayOpts::one_shot(SLOT_KIT, 100, 1500, GROUP_DRUM));
        for i in 0..1400 {
            assert!((c.next_frame().0 - 0.5 * edge(i, 1400, RATE)).abs() < 1e-6, "frame {i}");
        }
    }

    #[test]
    fn playing_every_hit_on_time_gives_the_song_back() {
        let (song, kit, hits) = song();
        let p = Pieces::new(kit.map(SongBuffer::new), &hits, RATE);
        let mine: Vec<usize> = (0..hits.len()).filter(|i| hits[*i].kind == DrumKind::Kick).collect();
        let rest = p.without(&song, &hits, &only(&mine));
        assert!(worst(&rest, &song) > 0.4, "de kicks zijn eruit");
        let hat = (0.76 * f64::from(RATE)) as usize * 2..(0.9 * f64::from(RATE)) as usize * 2;
        assert!(rest[hat.start] != 0.0 && p.without(&song, &hits, &only(&[1]))[hat.clone()] == song[hat], "wat je niet speelt blijft precies staan");
        let bufs = [(SLOT_MELODY, SongBuffer::new(rest)), (SLOT_KIT, p.kit[0].clone())];
        // De klok zit er hier een paar ms naast: de stukken lopen toch gelijk met het liedje.
        let play = |off: f64| {
            let mut ev = vec![OfflineEvent::Play(0.0, PlayOpts { slot: SLOT_MELODY, ..PlayOpts::song(0, usize::MAX, true) })];
            ev.extend(mine.iter().map(|i| {
                let (a, b) = p.cut(*i);
                OfflineEvent::Play(a as f64 / f64::from(RATE) - 0.02 + off, PlayOpts { sync: Some(a), ..PlayOpts::one_shot(SLOT_KIT, a, b, GROUP_DRUM) })
            }));
            ev.push(OfflineEvent::StopAll(1.9));
            render_offline(RATE, &bufs, &ev, 0.0)
        };
        for off in [0.0, -0.007, 0.011] {
            let out = play(off);
            // Het allereerste begin fadet in.
            assert!(worst(&out[1000..], &song[1000..out.len()]) < 1e-4, "{off}");
        }
        // Een klap missen: alleen die ene is stil.
        let alone = p.without(&song, &hits, &only(&mine[1..]));
        let first = 0..(0.95 * f64::from(RATE)) as usize * 2;
        assert_eq!(alone[first.clone()], song[first]);
    }

    #[test]
    fn a_piece_starts_just_before_its_tick() {
        let (_, kit, mut hits) = song();
        // De gevonden tijd zit er een paar ms naast.
        hits[0].time += 0.004;
        hits[3].time -= 0.003;
        let p = Pieces::new(kit.map(SongBuffer::new), &hits, RATE);
        for (i, t) in [(0, 0.5), (3, 1.0)] {
            let early = t - p.cut(i).0 as f64 / f64::from(RATE);
            assert!((0.002..0.005).contains(&early), "{early}");
        }
        assert_eq!(p.cut(0).1, p.cut(3).0, "de ene kick loopt tot de volgende");
    }

    #[test]
    fn without_the_ai_every_kind_gets_its_own_part_of_the_sound() {
        let (_, kit, hits) = song();
        let drums: Vec<f32> = (0..kit[0].len()).map(|i| kit.iter().map(|k| k[i]).sum()).collect();
        let parts = by_band(&drums, &hits, RATE);
        let sum = |x: &[f32], a: f64, b: f64| x[(a * f64::from(RATE)) as usize * 2..(b * f64::from(RATE)) as usize * 2].iter().map(|v| v * v).sum::<f32>();
        for k in [0, 2] {
            let left: Vec<f32> = parts[k].iter().zip(&kit[k]).map(|(a, b)| a - b).collect();
            assert!(sum(&left, 0.51, 0.7) < 0.1 * sum(&kit[k], 0.51, 0.7), "soort {k}");
        }
        assert!(parts[1].iter().chain(&parts[3]).all(|v| *v == 0.0));
    }

    #[test]
    fn the_nearest_clear_hit_of_a_kind_is_found() {
        let (_, _, mut hits) = song();
        assert_eq!(nearest(&hits, DrumKind::Kick, 0.56, 0.12, |_| true), Some(0));
        assert_eq!(nearest(&hits, DrumKind::Kick, 0.56, 0.12, |i| i != 0), None);
        assert_eq!(nearest(&hits, DrumKind::HiHat, 0.7, 0.12, |_| true), Some(2));
        hits[0].strength = 0.1;
        assert_eq!(nearest(&hits, DrumKind::Kick, 0.5, 0.12, |_| true), None, "een restje telt niet");
    }
}
