//! Samplerate omzetten (bv. 44,1 kHz-mp3 naar een 48 kHz-geluidskaart).
//! Windowed-sinc-interpolatie met een Blackman-venster: goede kwaliteit, geen extra crates.

const HALF_TAPS: usize = 12;
const TABLE_RES: usize = 512;

/// Zet stereo-interleaved audio om van `from` naar `to` Hz.
pub fn resample_stereo(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.len() < 4 || from == 0 || to == 0 {
        return input.to_vec();
    }
    let frames_in = input.len() / 2;
    let ratio = to as f64 / from as f64;
    let frames_out = ((frames_in as f64) * ratio).floor() as usize;
    // Bij omlaag samplen wordt de kern hieronder uitgerekt (`scale`), wat de
    // afsnijfrequentie automatisch verlaagt tegen aliasing.
    let table = build_table(0.97);
    let step = 1.0 / ratio;
    let mut out = Vec::with_capacity(frames_out * 2);
    let taps = HALF_TAPS as isize;
    // Bij omlaag samplen moet het venster breder worden (in invoersamples).
    let scale = if ratio < 1.0 { 1.0 / ratio } else { 1.0 };
    let span = (HALF_TAPS as f64 * scale).ceil() as isize;
    for i in 0..frames_out {
        let pos = i as f64 * step;
        let center = pos.floor() as isize;
        let frac = pos - center as f64;
        let (mut l, mut r, mut wsum) = (0.0f32, 0.0f32, 0.0f32);
        for k in (-span + 1)..=span {
            let idx = center + k;
            if idx < 0 || idx as usize >= frames_in {
                continue;
            }
            let x = (k as f64 - frac) / scale; // afstand in "sinc-eenheden"
            if x.abs() >= taps as f64 {
                continue;
            }
            let w = lookup(&table, x as f32);
            let j = idx as usize * 2;
            l += input[j] * w;
            r += input[j + 1] * w;
            wsum += w;
        }
        if wsum.abs() > 1e-6 {
            l /= wsum;
            r /= wsum;
        }
        out.push(l);
        out.push(r);
    }
    out
}

/// Leest stereo-audio op willekeurige (fractionele) posities met dezelfde windowed-sinc-kern,
/// voor een snelheid die per uitvoersample mag verschillen (Re-Pitch langs warpmarkers en
/// tempowissels). Buiten de invoer telt stilte.
pub struct Reader {
    table: Vec<f32>,
}

impl Default for Reader {
    fn default() -> Self {
        Self { table: build_table(0.97) }
    }
}

impl Reader {
    /// Eén stereoframe op invoerpositie `pos` (in frames). `speed` = invoerframes per
    /// uitvoerframe; boven 1 wordt de kern breder, wat de afsnijfrequentie verlaagt tegen aliasing.
    pub fn read(&self, input: &[f32], pos: f64, speed: f64) -> [f32; 2] {
        let frames = input.len() / 2;
        if !pos.is_finite() {
            return [0.0; 2];
        }
        let scale = if speed.is_finite() { speed.abs().clamp(1.0, 64.0) } else { 1.0 };
        let span = (HALF_TAPS as f64 * scale).ceil() as isize;
        let center = pos.floor() as isize;
        // Ver buiten de invoer: stilte zonder te rekenen.
        if center + span < 0 || center - span > frames as isize {
            return [0.0; 2];
        }
        let frac = pos - center as f64;
        let (mut l, mut r, mut wsum) = (0.0f32, 0.0f32, 0.0f32);
        for k in (-span + 1)..=span {
            let x = (k as f64 - frac) / scale;
            if x.abs() >= HALF_TAPS as f64 {
                continue;
            }
            let w = lookup(&self.table, x as f32);
            // Ook buiten de invoer meetellen: daar ligt stilte, de rand mag niet opgeblazen worden.
            wsum += w;
            let idx = center + k;
            if idx < 0 || idx as usize >= frames {
                continue;
            }
            let j = idx as usize * 2;
            l += input[j] * w;
            r += input[j + 1] * w;
        }
        if wsum.abs() > 1e-6 { [l / wsum, r / wsum] } else { [0.0; 2] }
    }
}

fn build_table(cutoff: f32) -> Vec<f32> {
    let n = HALF_TAPS * TABLE_RES + 1;
    (0..n)
        .map(|i| {
            let x = i as f32 / TABLE_RES as f32;
            let sinc = if x == 0.0 { cutoff } else { (std::f32::consts::PI * cutoff * x).sin() / (std::f32::consts::PI * x) };
            let t = x / HALF_TAPS as f32; // 0..1
            let window = 0.42 + 0.5 * (std::f32::consts::PI * t).cos() + 0.08 * (2.0 * std::f32::consts::PI * t).cos();
            sinc * window
        })
        .collect()
}

fn lookup(table: &[f32], x: f32) -> f32 {
    let pos = x.abs() * TABLE_RES as f32;
    let i = pos as usize;
    if i + 1 >= table.len() {
        return 0.0;
    }
    let f = pos - i as f32;
    table[i] * (1.0 - f) + table[i + 1] * f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f32, secs: f32) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn keeps_length_and_pitch() {
        let input = sine(44100, 1000.0, 0.5);
        let out = resample_stereo(&input, 44100, 48000);
        let expected = (input.len() / 2) as f64 * 48000.0 / 44100.0;
        assert!(((out.len() / 2) as f64 - expected).abs() < 2.0);
        // Vergelijk met een ideale sinus op 48 kHz (midden van het signaal).
        let ideal = sine(48000, 1000.0, 0.5);
        let mut err = 0.0f32;
        for i in 2000..20000 {
            err = err.max((out[i * 2] - ideal[i * 2]).abs());
        }
        assert!(err < 0.01, "fout te groot: {err}");
    }

    #[test]
    fn identity() {
        let input = sine(48000, 440.0, 0.1);
        assert_eq!(resample_stereo(&input, 48000, 48000), input);
    }
}
