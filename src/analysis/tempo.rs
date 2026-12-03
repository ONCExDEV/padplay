//! Tempo schatten en tellen (beats) vinden.
//! Tempo via autocorrelatie van de onset-curve, tellen via dynamisch programmeren (Ellis, 2007).

use super::dsp::Features;

pub const MIN_BPM: f32 = 60.0;
pub const MAX_BPM: f32 = 200.0;

/// Schat het tempo in BPM.
pub fn estimate_bpm(f: &Features) -> f32 {
    let onset = &f.onset;
    let fps = f.fps;
    let n = onset.len();
    if n < 64 {
        return 120.0;
    }
    let min_lag = (fps * 60.0 / MAX_BPM).floor().max(1.0) as usize;
    let max_lag = ((fps * 60.0 / MIN_BPM).ceil() as usize).min(n / 2);
    // Gladmaken zodat een tel die tussen twee frames valt niet benadeeld wordt.
    let smooth_onset = gaussian_smooth(onset, 1.5);
    let ac = autocorr(&smooth_onset, max_lag * 4 + 3);
    let ac_at = |lag: f32| -> f32 {
        let i = lag.floor() as usize;
        if i + 1 >= ac.len() {
            return 0.0;
        }
        let fr = lag - i as f32;
        ac[i] * (1.0 - fr) + ac[i + 1] * fr
    };
    let score = |lag: f32| -> f32 {
        let bpm = 60.0 * fps / lag;
        // Voorkeur rond 120 BPM, ongeveer 1 octaaf breed.
        let w = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        // "Kam": een echte tel herhaalt zich ook na 2, 3 en 4 tellen.
        // Dat voorkomt dat ritmes van 3 achtsten (1,5 tel) als tempo gekozen worden.
        let mut s = 0.0;
        let mut norm = 0.0;
        for k in 1..=4 {
            let wk = 1.0 / (k as f32).sqrt();
            s += wk * ac_at(k as f32 * lag);
            norm += wk;
        }
        w * s / norm
    };
    let mut best = min_lag as f32;
    let mut best_s = f32::MIN;
    let mut lag = min_lag as f32;
    while lag <= max_lag as f32 {
        let s = score(lag);
        if s > best_s {
            best_s = s;
            best = lag;
        }
        lag += 0.05;
    }
    60.0 * fps / best
}

fn gaussian_smooth(x: &[f32], sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let ks: f32 = k.iter().sum();
    let n = x.len() as isize;
    (0..n)
        .map(|i| {
            let mut s = 0.0;
            for (j, w) in (-r..=r).zip(&k) {
                let idx = i + j;
                if idx >= 0 && idx < n {
                    s += x[idx as usize] * w;
                }
            }
            s / ks
        })
        .collect()
}

fn autocorr(x: &[f32], max_lag: usize) -> Vec<f32> {
    let n = x.len();
    let mean = x.iter().sum::<f32>() / n as f32;
    let y: Vec<f32> = x.iter().map(|v| v - mean).collect();
    (0..max_lag.min(n))
        .map(|lag| {
            let mut s = 0.0f32;
            for i in lag..n {
                s += y[i] * y[i - lag];
            }
            s / (n - lag) as f32
        })
        .collect()
}

/// Vind de tellen (frame-indices) bij een gegeven tempo.
pub fn track_beats(f: &Features, bpm: f32) -> Vec<usize> {
    let onset = &f.onset;
    let n = onset.len();
    if n < 4 {
        return Vec::new();
    }
    let period = 60.0 * f.fps / bpm;
    let tightness = 100.0f32;
    // Iets gladder maken zodat de DP niet aan ruis blijft hangen.
    let local: Vec<f32> = smooth(onset, (period / 32.0).max(1.0) as usize);
    let mut score = vec![0.0f32; n];
    let mut back = vec![usize::MAX; n];
    let lo = (period / 2.0).round() as usize;
    let hi = (period * 2.0).round() as usize;
    for t in 0..n {
        let mut best = 0.0f32;
        let mut arg = usize::MAX;
        if t >= lo {
            let start = t.saturating_sub(hi);
            for p in start..=t - lo {
                let d = (t - p) as f32 / period;
                let s = score[p] - tightness * d.ln().powi(2);
                if arg == usize::MAX || s > best {
                    best = s;
                    arg = p;
                }
            }
        }
        if arg != usize::MAX && best > 0.0 {
            score[t] = local[t] + best;
            back[t] = arg;
        } else {
            score[t] = local[t];
            back[t] = usize::MAX;
        }
    }
    // Start bij de beste score in de laatste periode.
    let tail = (period.ceil() as usize).min(n);
    let mut t = (n - tail..n).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(n - 1);
    let mut beats = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    beats
}

fn smooth(x: &[f32], half: usize) -> Vec<f32> {
    super::dsp::moving_average(x, half)
}

/// Tellen gelijkmatig maken (vaste-tempo-raster) als het liedje een vast tempo heeft,
/// en het raster doortrekken tot begin en einde.
pub fn regularize(beat_times: &[f64], duration: f64) -> (Vec<f64>, f64) {
    if beat_times.len() < 8 {
        let period = 0.5;
        let mut v = Vec::new();
        let mut t = 0.0;
        while t < duration {
            v.push(t);
            t += period;
        }
        return (v, 60.0 / period);
    }
    // Mediaan-periode.
    let mut diffs: Vec<f64> = beat_times.windows(2).map(|w| w[1] - w[0]).collect();
    diffs.sort_by(|a, b| a.total_cmp(b));
    let median = diffs[diffs.len() / 2];
    // Lineaire regressie van beat-tijd op index (tellen met gaten worden overgeslagen).
    let mut idx = Vec::with_capacity(beat_times.len());
    let mut k = 0i64;
    idx.push(0i64);
    for w in beat_times.windows(2) {
        k += ((w[1] - w[0]) / median).round().max(1.0) as i64;
        idx.push(k);
    }
    let n = idx.len() as f64;
    let mx = idx.iter().map(|&i| i as f64).sum::<f64>() / n;
    let my = beat_times.iter().sum::<f64>() / n;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for (i, t) in idx.iter().zip(beat_times) {
        sxx += (*i as f64 - mx).powi(2);
        sxy += (*i as f64 - mx) * (t - my);
    }
    let period = if sxx > 0.0 { sxy / sxx } else { median };
    let offset = my - period * mx;
    // Hoe goed past het raster? Bij een vast tempo blijven de afwijkingen klein.
    let residual: f64 = idx
        .iter()
        .zip(beat_times)
        .map(|(i, t)| (t - (offset + period * *i as f64)).abs())
        .sum::<f64>()
        / n;
    let steady = residual < period * 0.08;
    let mut out = Vec::new();
    if steady {
        // Vast raster van begin tot eind.
        let first = offset - period * ((offset / period).floor());
        let mut t = first;
        while t < duration - 0.05 {
            out.push(t);
            t += period;
        }
    } else {
        // Wisselend tempo: echte tellen houden, alleen begin/einde aanvullen.
        let mut t = beat_times[0] - median;
        let mut head = Vec::new();
        while t > 0.0 {
            head.push(t);
            t -= median;
        }
        head.reverse();
        out.extend(head);
        out.extend_from_slice(beat_times);
        let mut t = beat_times[beat_times.len() - 1] + median;
        while t < duration - 0.05 {
            out.push(t);
            t += median;
        }
    }
    (out, 60.0 / period)
}

/// Kies op welke tel van de 4 een maat begint (meeste bas/kick + harmonische verandering).
pub fn downbeat_phase(f: &Features, beat_times: &[f64]) -> usize {
    if beat_times.len() < 8 {
        return 0;
    }
    let mut scores = [0.0f32; 4];
    let mut prev_chroma: Option<[f32; 12]> = None;
    for (i, &t) in beat_times.iter().enumerate() {
        let fr = f.time_frame(t).min(f.n_frames.saturating_sub(1));
        // Kick-energie rond de tel.
        let lo = fr.saturating_sub(2);
        let hi = (fr + 3).min(f.n_frames);
        let kick = f.low_onset[lo..hi].iter().cloned().fold(0.0f32, f32::max);
        // Akkoordwissel t.o.v. vorige tel.
        let ch = f.chroma[fr];
        let change = prev_chroma.map(|p| p.iter().zip(&ch).map(|(a, b)| (a - b).abs()).sum::<f32>()).unwrap_or(0.0);
        prev_chroma = Some(ch);
        scores[i % 4] += kick + 2.0 * change;
    }
    (0..4).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0)
}
