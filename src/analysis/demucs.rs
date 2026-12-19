//! Een liedje splitsen met AI (HT-Demucs): drums, bas, zang en de rest.
//!
//! Het model en de rekenmotor zijn een optionele download (`download::Extra::Split`). De motor
//! (`onnxruntime.dll`) wordt pas geladen als er echt iets gesplitst wordt. Alles gebeurt op deze
//! computer, met de helft van de rekenkernen, zodat je ondertussen kunt blijven spelen.

use crate::audio::resample::resample_stereo;
use crate::download::Extra;
use anyhow::{Context, anyhow, bail};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Het model werkt alleen op deze samplefrequentie en met stukken van deze lengte (7,8 s).
pub const RATE: u32 = 44_100;
const SEGMENT: usize = 343_980;
const OVERLAP: usize = SEGMENT / 4;

/// De vier sporen, stereo en even lang, op `RATE`. Samen zijn ze precies het origineel.
pub struct Split {
    pub drums: Vec<f32>,
    pub bass: Vec<f32>,
    pub vocals: Vec<f32>,
    pub rest: Vec<f32>,
}

/// Voortgang (0..1000) en stoppen, te delen met de interface.
#[derive(Default)]
pub struct Progress {
    pub permille: AtomicU32,
    pub cancel: AtomicBool,
}

/// De rekenmotor wordt één keer geladen en blijft dan klaarstaan.
static ENGINE: Mutex<Option<Environment>> = Mutex::new(None);

fn engine() -> anyhow::Result<Environment> {
    let mut ready = ENGINE.lock().map_err(|_| anyhow!("rekenmotor vastgelopen"))?;
    if let Some(e) = &*ready {
        return Ok(e.clone());
    }
    let env = ort::init_from(Extra::Split.file(0))
        .map_err(|e| anyhow!("de rekenmotor start niet: {e}"))?
        .with_name("padplay")
        .with_telemetry(false)
        .build()
        .map_err(|e| anyhow!("de rekenmotor start niet: {e}"))?;
    *ready = Some(env.clone());
    Ok(env)
}

/// Helft van de kernen: snel genoeg, en het spelen hapert niet.
fn threads() -> usize {
    (std::thread::available_parallelism().map_or(4, |n| n.get()) / 2).clamp(1, 12)
}

/// Splits `stereo` (interleaved op `rate`).
pub fn split(stereo: &[f32], rate: u32, progress: &Progress) -> anyhow::Result<Split> {
    if !Extra::Split.ready() {
        bail!("de AI om te splitsen is nog niet gedownload");
    }
    let env = engine()?;
    let mix = resample_stereo(stereo, rate, RATE);
    let frames = mix.len() / 2;
    if frames < RATE as usize / 2 {
        bail!("dit is te kort om te splitsen");
    }
    let build = || -> ort::Result<Session> { Session::builder(&env)?.with_intra_threads(threads())?.with_intra_op_spinning(false)?.commit_from_file(Extra::Split.file(1)) };
    let mut session = build().map_err(|e| anyhow!("het AI-model laadt niet: {e}"))?;

    // Gemiddelde en sterkte gelijktrekken, zoals het model het geleerd heeft.
    let mean = mix.iter().map(|x| f64::from(*x)).sum::<f64>() / mix.len() as f64;
    let var = mix.as_chunks::<2>().0.iter().map(|f| (f64::from(f[0] + f[1]) * 0.5 - mean).powi(2)).sum::<f64>() / frames as f64;
    let (mean, std) = (mean as f32, (var.sqrt() as f32).max(1e-5));

    let stride = SEGMENT - OVERLAP;
    let chunks = frames.saturating_sub(OVERLAP).div_ceil(stride).max(1);
    // Volgorde van het model: drums, bas, rest, zang. De rest rekenen we zelf uit.
    let mut out: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0.0f32; frames * 2]);
    let mut weight = vec![0.0f32; frames];
    let mut input = vec![0.0f32; SEGMENT * 2];
    for c in 0..chunks {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("");
        }
        progress.permille.store((c * 1000 / chunks) as u32, Ordering::Relaxed);
        let at = c * stride;
        let n = SEGMENT.min(frames - at);
        input.fill(0.0);
        for i in 0..n {
            input[i] = (mix[(at + i) * 2] - mean) / std;
            input[SEGMENT + i] = (mix[(at + i) * 2 + 1] - mean) / std;
        }
        let tensor = TensorRef::from_array_view(([1usize, 2, SEGMENT], input.as_slice())).map_err(|e| anyhow!("{e}"))?;
        let result = session.run(ort::inputs!["mix" => tensor]).map_err(|e| anyhow!("splitsen mislukt: {e}"))?;
        let (shape, data) = result["stems"].try_extract_tensor::<f32>().map_err(|e| anyhow!("{e}"))?;
        if data.len() != 4 * 2 * SEGMENT {
            bail!("onverwacht antwoord van het AI-model ({shape:?})");
        }
        for i in 0..n {
            // In de overlap vloeit het ene stuk over in het volgende.
            let up = if c > 0 && i < OVERLAP { (i + 1) as f32 / OVERLAP as f32 } else { 1.0 };
            let down = if c + 1 < chunks && i >= stride { (SEGMENT - i) as f32 / OVERLAP as f32 } else { 1.0 };
            let w = up.min(down);
            let f = at + i;
            weight[f] += w;
            for (stem, source) in out.iter_mut().zip([0usize, 1, 3]) {
                let base = source * 2 * SEGMENT + i;
                stem[f * 2] += (data[base] * std) * w;
                stem[f * 2 + 1] += (data[base + SEGMENT] * std) * w;
            }
        }
    }
    for stem in &mut out {
        for (f, w) in stem.as_chunks_mut::<2>().0.iter_mut().zip(&weight) {
            f[0] /= w.max(1e-6);
            f[1] /= w.max(1e-6);
        }
    }
    progress.permille.store(1000, Ordering::Relaxed);
    let [drums, bass, vocals] = out;
    // De rest = wat overblijft: zo gaat er niets verloren en klinken alle sporen samen als het origineel.
    let rest = (0..mix.len()).map(|i| mix[i] - drums[i] - bass[i] - vocals[i]).collect();
    Ok(Split { drums, bass, vocals, rest })
}

/// Een bestand splitsen.
pub fn split_file(path: &std::path::Path, progress: &Progress) -> anyhow::Result<Split> {
    let a = crate::audio::decode_file(path).context("kan het liedje niet lezen")?;
    split(&a.samples, a.sample_rate, progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Met het echte model: `PADPLAY_DATA_DIR=… PADPLAY_SONG=… cargo test --release -- --ignored splits_a_real_song`.
    #[test]
    #[ignore]
    fn splits_a_real_song() {
        let song = std::env::var("PADPLAY_SONG").expect("PADPLAY_SONG");
        let a = crate::audio::decode_file(std::path::Path::new(&song)).unwrap();
        let secs = std::env::var("PADPLAY_SECS").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(40);
        let from = a.frames() / 3;
        let to = (from + secs * a.sample_rate as usize).min(a.frames());
        let part = &a.samples[from * 2..to * 2];
        let t = std::time::Instant::now();
        let s = split(part, a.sample_rate, &Progress::default()).unwrap();
        let took = t.elapsed().as_secs_f32();
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        println!("{secs} s muziek in {took:.1} s · drums {:.3} bas {:.3} zang {:.3} rest {:.3}", rms(&s.drums), rms(&s.bass), rms(&s.vocals), rms(&s.rest));
        assert!(rms(&s.drums) > 0.001);
        if let Ok(dir) = std::env::var("PADPLAY_OUT") {
            for (n, v) in [("drums", &s.drums), ("bas", &s.bass), ("zang", &s.vocals), ("rest", &s.rest)] {
                crate::audio::engine::write_wav(&std::path::Path::new(&dir).join(format!("{n}.wav")), RATE, v).unwrap();
            }
        }
    }
}
