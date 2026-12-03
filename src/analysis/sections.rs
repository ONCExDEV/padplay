//! Het liedje opdelen in delen (intro, couplet, refrein …) en herhalingen herkennen.

use super::dsp::{Features, N_BANDS, mean, std_dev};

#[derive(Clone, Debug)]
pub struct RawSection {
    pub start_bar: usize,
    pub end_bar: usize,
    pub label: usize,
}

/// Kenmerkvector per maat.
pub fn bar_features(f: &Features, bar_times: &[f64], duration: f64) -> (Vec<Vec<f32>>, Vec<f32>) {
    let n = bar_times.len();
    let mut feats = Vec::with_capacity(n);
    let mut energy = Vec::with_capacity(n);
    for i in 0..n {
        let a = f.time_frame(bar_times[i]).min(f.n_frames.saturating_sub(1));
        let end_t = if i + 1 < n { bar_times[i + 1] } else { duration };
        let b = f.time_frame(end_t).clamp(a + 1, f.n_frames.max(a + 1));
        let b = b.min(f.n_frames);
        let len = (b - a).max(1) as f32;
        let mut v = vec![0.0f32; N_BANDS + 12];
        let mut e = 0.0f32;
        for t in a..b {
            for k in 0..N_BANDS {
                v[k] += f.bands[t][k];
            }
            for k in 0..12 {
                v[N_BANDS + k] += f.chroma[t][k];
            }
            e += f.rms[t];
        }
        for x in v.iter_mut() {
            *x /= len;
        }
        feats.push(v);
        energy.push(e / len);
    }
    // Per kenmerk z-normaliseren over het hele liedje, chroma iets zwaarder laten wegen.
    let dims = N_BANDS + 12;
    for d in 0..dims {
        let col: Vec<f32> = feats.iter().map(|v| v[d]).collect();
        let m = mean(&col);
        let s = std_dev(&col).max(1e-6);
        let w = if d >= N_BANDS { 1.3 } else { 1.0 };
        for v in feats.iter_mut() {
            v[d] = (v[d] - m) / s * w;
        }
    }
    (feats, energy)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na <= 0.0 || nb <= 0.0 { 0.0 } else { dot / (na.sqrt() * nb.sqrt()) }
}

pub fn similarity_matrix(feats: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let n = feats.len();
    let mut m = vec![vec![0.0f32; n]; n];
    for i in 0..n {
        for j in i..n {
            let s = cosine(&feats[i], &feats[j]);
            m[i][j] = s;
            m[j][i] = s;
        }
    }
    m
}

/// Hoe sterk er bij elke maat iets nieuws begint (checkerboard-kernel over de matrix).
pub fn novelty(ssm: &[Vec<f32>], half: usize) -> Vec<f32> {
    let n = ssm.len() as isize;
    let h = half as isize;
    (0..n)
        .map(|b| {
            let mut s = 0.0f32;
            let mut wsum = 0.0f32;
            for i in -h..h {
                for j in -h..h {
                    let (r, c) = (b + i, b + j);
                    if r < 0 || c < 0 || r >= n || c >= n {
                        continue;
                    }
                    let (u, v) = ((i as f32 + 0.5) / h as f32, (j as f32 + 0.5) / h as f32);
                    let w = (-(u * u + v * v)).exp();
                    // binnen hetzelfde blok positief, over de grens negatief
                    let same_side = (i < 0) == (j < 0);
                    s += if same_side { w } else { -w } * ssm[r as usize][c as usize];
                    wsum += w;
                }
            }
            if wsum > 0.0 { (s / wsum).max(0.0) } else { 0.0 }
        })
        .collect()
}

/// Grenzen kiezen en delen labelen.
pub fn segment(ssm: &[Vec<f32>], bar_energy: &[f32]) -> Vec<RawSection> {
    let n = ssm.len();
    if n == 0 {
        return Vec::new();
    }
    if n < 8 {
        return vec![RawSection { start_bar: 0, end_bar: n, label: 0 }];
    }
    let nov = novelty(ssm, 4);
    // Delen beginnen meestal op een veelvoud van 4 maten: kies de beste verschuiving.
    let mut best_off = 0;
    let mut best_sum = f32::MIN;
    for off in 0..4 {
        let s: f32 = (off..n).step_by(4).map(|b| nov[b]).sum();
        if s > best_sum {
            best_sum = s;
            best_off = off;
        }
    }
    let aligned: Vec<usize> = (best_off..n).step_by(4).filter(|&b| b > 0 && b + 2 < n).collect();
    let vals: Vec<f32> = aligned.iter().map(|&b| nov[b]).collect();
    let m = mean(&vals);
    let sd = std_dev(&vals);
    let max = vals.iter().cloned().fold(0.0f32, f32::max);
    let thr = (m + 0.3 * sd).max(max * 0.3);
    let mut bounds = vec![0usize];
    for (k, &b) in aligned.iter().enumerate() {
        let v = vals[k];
        let left = if k > 0 { vals[k - 1] } else { 0.0 };
        let right = if k + 1 < vals.len() { vals[k + 1] } else { 0.0 };
        if v >= thr && v >= left && v >= right {
            bounds.push(b);
        }
    }
    bounds.push(n);
    bounds.dedup();
    // Te korte stukken samenvoegen (minimaal 4 maten, behalve aan het begin).
    let mut merged = vec![bounds[0]];
    for w in bounds.windows(2) {
        let start = *merged.last().unwrap();
        if w[1] - start < 4 && w[1] != n && start != 0 {
            continue;
        }
        if w[1] - start < 2 && start == 0 && w[1] != n {
            continue;
        }
        merged.push(w[1]);
    }
    if *merged.last().unwrap() != n {
        merged.push(n);
    }
    // Laatste stuk te kort? Plak het aan het vorige.
    if merged.len() > 2 && n - merged[merged.len() - 2] < 2 {
        let l = merged.len();
        merged.remove(l - 2);
    }
    // Te lange stukken (> 16 maten) splitsen in blokken van 8 voor meer variatie.
    let mut final_bounds = vec![merged[0]];
    for w in merged.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut s = a;
        while b - s > 16 {
            s += 8;
            final_bounds.push(s);
        }
        final_bounds.push(b);
    }
    final_bounds.dedup();

    // Labelen: vergelijk delen maat-voor-maat over de diagonaal.
    let segs: Vec<(usize, usize)> = final_bounds.windows(2).map(|w| (w[0], w[1])).collect();
    let seq_sim = |a: (usize, usize), b: (usize, usize)| -> f32 {
        let len = (a.1 - a.0).min(b.1 - b.0);
        if len == 0 {
            return 0.0;
        }
        (0..len).map(|i| ssm[a.0 + i][b.0 + i]).sum::<f32>() / len as f32
    };
    let mut all_sims = Vec::new();
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            all_sims.push(seq_sim(segs[i], segs[j]));
        }
    }
    let sim_thr = if all_sims.is_empty() { 1.0 } else { (mean(&all_sims) + 0.6 * std_dev(&all_sims)).clamp(0.35, 0.85) };
    let mut labels: Vec<usize> = Vec::new();
    let mut reps: Vec<usize> = Vec::new(); // eerste segment van elk label
    for (i, seg) in segs.iter().enumerate() {
        let mut best: Option<(usize, f32)> = None;
        for (label, &rep) in reps.iter().enumerate() {
            let s = seq_sim(*seg, segs[rep]);
            if s >= sim_thr && best.is_none_or(|(_, bs)| s > bs) {
                best = Some((label, s));
            }
        }
        match best {
            Some((label, _)) => labels.push(label),
            None => {
                labels.push(reps.len());
                reps.push(i);
            }
        }
    }
    // Max 8 verschillende labels: voeg de minst voorkomende samen met het meest gelijkende.
    while reps.len() > 8 {
        let counts: Vec<usize> = (0..reps.len()).map(|l| labels.iter().filter(|x| **x == l).count()).collect();
        let victim = (0..reps.len()).min_by_key(|l| counts[*l]).unwrap();
        let target = (0..reps.len())
            .filter(|l| *l != victim)
            .max_by(|a, b| seq_sim(segs[reps[victim]], segs[reps[*a]]).total_cmp(&seq_sim(segs[reps[victim]], segs[reps[*b]])))
            .unwrap();
        for l in labels.iter_mut() {
            if *l == victim {
                *l = target;
            }
        }
        reps.remove(victim);
        for l in labels.iter_mut() {
            if *l > victim {
                *l -= 1;
            }
        }
    }
    let _ = bar_energy;
    segs.iter().zip(labels).map(|(s, label)| RawSection { start_bar: s.0, end_bar: s.1, label }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetische matrix: A(8) B(8) A(8) B(8) C(4).
    #[test]
    fn finds_repeating_blocks() {
        let pattern = [0usize, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2];
        let feats: Vec<Vec<f32>> = pattern
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let mut v = vec![0.0f32; 6];
                v[p * 2] = 1.0;
                v[p * 2 + 1] = 0.3 + 0.05 * ((i % 3) as f32);
                v
            })
            .collect();
        let ssm = similarity_matrix(&feats);
        let energy = vec![1.0; pattern.len()];
        let segs = segment(&ssm, &energy);
        let starts: Vec<usize> = segs.iter().map(|s| s.start_bar).collect();
        assert_eq!(starts, vec![0, 8, 16, 24, 32], "{segs:?}");
        let labels: Vec<usize> = segs.iter().map(|s| s.label).collect();
        assert_eq!(labels, vec![0, 1, 0, 1, 2]);
    }
}
