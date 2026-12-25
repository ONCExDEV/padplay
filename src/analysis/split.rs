//! Een liedje splitsen met AI. Eerst haalt SCNet het uit elkaar in drums, bas, zang en de rest; daarna
//! haalt DrumSep de drums uit elkaar in kick, snare, bekkens (hi-hats) en toms.
//!
//! De modellen en de rekenmotor zijn een optionele download (`download::Extra::Split`). De motor
//! (`onnxruntime.dll`) wordt pas geladen als er echt iets gesplitst wordt. Het rekenen gebeurt op de
//! videokaart (DirectML, elke kaart met DirectX 12). Kan dat niet, of klopt de uitkomst daar niet, dan
//! doet de processor het, met de helft van de kernen, zodat je ondertussen kunt blijven spelen.

use crate::audio::resample::resample_stereo;
use crate::download::Extra;
use anyhow::{Context, anyhow, bail};
use ort::environment::Environment;
use ort::ep::directml::{DirectML, PerformancePreference};
use ort::session::Session;
use ort::value::TensorRef;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// De modellen werken alleen op deze samplefrequentie.
pub const RATE: u32 = 44_100;
const FFT: usize = 4096;
const HOP: usize = 1024;

/// Alle sporen, stereo en even lang, op `RATE`. Drums, bas, zang en rest zijn samen precies het origineel.
#[derive(Default)]
pub struct Split {
    pub drums: Vec<f32>,
    pub bass: Vec<f32>,
    pub vocals: Vec<f32>,
    pub rest: Vec<f32>,
    /// De drums nog eens uit elkaar: kick, snare, hi-hats en bekkens, toms.
    pub kit: [Vec<f32>; 4],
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
    let mut ready = ENGINE.lock().map_err(|_| anyhow!(t!("rekenmotor vastgelopen", "the engine crashed")))?;
    if let Some(e) = &*ready {
        return Ok(e.clone());
    }
    // Eerst onze eigen DirectML: die van Windows zelf is vaak te oud. Lukt het niet, dan rekent de processor.
    let _ = ort::util::preload_dylib(Extra::Split.file(1));
    let env = ort::init_from(Extra::Split.file(0))
        .map_err(|e| anyhow!(tf!("de rekenmotor start niet: {e}", "the engine does not start: {e}")))?
        .with_name("padplay")
        .with_telemetry(false)
        .build()
        .map_err(|e| anyhow!(tf!("de rekenmotor start niet: {e}", "the engine does not start: {e}")))?;
    *ready = Some(env.clone());
    Ok(env)
}

/// Helft van de kernen: snel genoeg, en het spelen hapert niet.
fn threads() -> usize {
    (std::thread::available_parallelism().map_or(4, |n| n.get()) / 2).clamp(1, 12)
}

fn open(env: &Environment, file: &Path, gpu: bool) -> anyhow::Result<Session> {
    let build = || -> ort::Result<Session> {
        let mut b = Session::builder(env)?.with_intra_threads(threads())?.with_intra_op_spinning(false)?;
        if !gpu {
            return b.commit_from_file(file);
        }
        // DirectML voegt rekenstappen samen en maakt daar bij deze modellen fouten mee (alles klinkt dan als
        // ruis). Zonder dat samenvoegen klopt het tot op de afronding.
        b.with_memory_pattern(false)?
            .with_parallel_execution(false)?
            .with_config_entry("ep.dml.disable_graph_fusion", "1")?
            .with_execution_providers([DirectML::default().with_performance_preference(PerformancePreference::HighPerformance).build().error_on_failure()])?
            .commit_from_file(file)
    };
    build().map_err(|e| anyhow!(tf!("het AI-model laadt niet: {e}", "the AI model does not load: {e}")))
}

/// Eén van de twee modellen: hoe een stuk geluid erin gaat en hoe de sporen eruit komen.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Song,
    Drums,
}

impl Kind {
    /// Lengte van een stuk (samples).
    fn segment(self) -> usize {
        match self {
            Kind::Song => 486_400,
            Kind::Drums => 441_000,
        }
    }

    fn frames(self) -> usize {
        match self {
            Kind::Song => 476,
            Kind::Drums => 431,
        }
    }

    fn bins(self) -> usize {
        match self {
            Kind::Song => FFT / 2 + 1,
            Kind::Drums => FFT / 2,
        }
    }

    /// SCNet leerde zonder vensterfunctie, DrumSep met een Hann-venster.
    fn window(self) -> Vec<f32> {
        match self {
            Kind::Song => vec![1.0; FFT],
            Kind::Drums => (0..FFT).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos()).collect(),
        }
    }

    /// Midden van het eerste venster.
    fn first(self) -> usize {
        match self {
            Kind::Song => 0,
            Kind::Drums => HOP / 2,
        }
    }
}

struct Model {
    kind: Kind,
    file: PathBuf,
    env: Environment,
    session: Session,
    gpu: bool,
    /// De videokaart is al eens nagerekend.
    trusted: bool,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
}

impl Model {
    fn new(env: &Environment, kind: Kind, file: PathBuf) -> anyhow::Result<Self> {
        let wanted = std::env::var_os("PADPLAY_CPU").is_none();
        let fast = if wanted { open(env, &file, true).inspect_err(|e| eprintln!("splitsen op de videokaart gaat niet: {e:#}")).ok() } else { None };
        let gpu = fast.is_some();
        let session = match fast {
            Some(s) => s,
            None => open(env, &file, false)?,
        };
        let mut plan = FftPlanner::<f32>::new();
        Ok(Self { kind, file, env: env.clone(), session, gpu, trusted: !gpu, window: kind.window(), fft: plan.plan_fft_forward(FFT), ifft: plan.plan_fft_inverse(FFT) })
    }

    /// Een stuk (stereo, `segment` lang) naar vier sporen.
    fn run(&mut self, x: &[f32]) -> anyhow::Result<[Vec<f32>; 4]> {
        let first = self.infer(x);
        if !self.gpu {
            return first;
        }
        let power = |v: &mut dyn Iterator<Item = f32>| v.map(|s| f64::from(s * s)).sum::<f64>();
        let loud = power(&mut x.iter().copied());
        // Alle sporen samen horen weer het geluid te zijn dat erin ging. Sommige videokaarten rekenen verkeerd.
        let fits = |s: &[Vec<f32>; 4]| power(&mut (0..x.len()).map(|i| x[i] - s.iter().map(|v| v[i]).sum::<f32>())) < loud * 0.05;
        match first {
            Ok(s) if self.trusted || loud < x.len() as f64 * 1e-6 => return Ok(s),
            Ok(s) if fits(&s) => {
                self.trusted = true;
                return Ok(s);
            }
            Ok(_) => eprintln!("de videokaart rekent verkeerd; verder op de processor"),
            Err(e) => eprintln!("de videokaart stopte: {e:#}"),
        }
        self.session = open(&self.env, &self.file, false)?;
        (self.gpu, self.trusted) = (false, true);
        self.infer(x)
    }

    fn infer(&mut self, x: &[f32]) -> anyhow::Result<[Vec<f32>; 4]> {
        let (seg, frames, bins) = (self.kind.segment(), self.kind.frames(), self.kind.bins());
        let spec = spectrum_of(x, self.kind, &self.window, &*self.fft);
        let shape = [1usize, 4, bins, frames];
        let fail = |e: ort::Error| anyhow!(tf!("splitsen mislukt: {e}", "splitting failed: {e}"));
        let tensor = TensorRef::from_array_view((shape, spec.as_slice())).map_err(fail)?;
        if self.kind == Kind::Song {
            let out = self.session.run(ort::inputs!["spec" => tensor]).map_err(fail)?;
            let (_, stems) = out["stems"].try_extract_tensor::<f32>().map_err(fail)?;
            if stems.len() != 4 * spec.len() {
                bail!(t!("onverwacht antwoord van het AI-model", "unexpected answer from the AI model"));
            }
            return Ok(std::array::from_fn(|k| waves(&stems[k * spec.len()..][..spec.len()], self.kind, &self.window, &*self.ifft)));
        }
        // Dit model wil het geluid zelf er ook bij, eerst links en dan rechts.
        let flat: Vec<f32> = (0..2).flat_map(|c| x.iter().skip(c).step_by(2).copied()).collect();
        let mix = TensorRef::from_array_view(([1usize, 2, seg], flat.as_slice())).map_err(fail)?;
        let out = self.session.run(ort::inputs!["mix" => mix, "mag" => tensor]).map_err(fail)?;
        let (_, freq) = out["freq_out"].try_extract_tensor::<f32>().map_err(fail)?;
        let (_, time) = out["time_out"].try_extract_tensor::<f32>().map_err(fail)?;
        if freq.len() != 4 * spec.len() || time.len() != 4 * 2 * seg {
            bail!(t!("onverwacht antwoord van het AI-model", "unexpected answer from the AI model"));
        }
        Ok(std::array::from_fn(|k| {
            let mut w = waves(&freq[k * spec.len()..][..spec.len()], self.kind, &self.window, &*self.ifft);
            let t = &time[k * 2 * seg..][..2 * seg];
            for (i, f) in w.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                f[0] += t[i];
                f[1] += t[seg + i];
            }
            w
        }))
    }
}

/// Buiten het stuk loopt het geluid gespiegeld door.
fn mirror(i: isize, len: usize) -> usize {
    let last = len as isize - 1;
    let i = i.abs();
    (if i > last { 2 * last - i } else { i }).clamp(0, last) as usize
}

/// Spectrogram: links reëel, links imaginair, rechts reëel, rechts imaginair; elk `bins` × `frames`.
fn spectrum_of(x: &[f32], kind: Kind, window: &[f32], fft: &dyn Fft<f32>) -> Vec<f32> {
    let (len, frames, bins) = (x.len() / 2, kind.frames(), kind.bins());
    let mut out = vec![0.0f32; 4 * bins * frames];
    let mut buf = vec![Complex32::default(); FFT];
    let scale = 0.5 / (FFT as f32).sqrt();
    for f in 0..frames {
        let s0 = (f * HOP + kind.first()) as isize - (FFT / 2) as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let k = mirror(s0 + i as isize, len);
            *b = Complex32::new(x[k * 2], x[k * 2 + 1]) * window[i];
        }
        fft.process(&mut buf);
        for k in 0..bins {
            // Links en rechts gingen er samen in als één complex signaal: hier weer uit elkaar.
            let (a, b) = (buf[k], buf[(FFT - k) % FFT].conj());
            let (l, r) = ((a + b) * scale, (a - b) * scale);
            for (c, v) in [l.re, l.im, r.im, -r.re].into_iter().enumerate() {
                out[(c * bins + k) * frames + f] = v;
            }
        }
    }
    out
}

/// Van spectrogram terug naar geluid.
fn waves(spec: &[f32], kind: Kind, window: &[f32], ifft: &dyn Fft<f32>) -> Vec<f32> {
    let (len, frames, bins) = (kind.segment(), kind.frames(), kind.bins());
    let mut out = vec![0.0f32; len * 2];
    let mut sum = vec![0.0f32; len];
    let mut buf = vec![Complex32::default(); FFT];
    let scale = 1.0 / (FFT as f32).sqrt();
    for f in 0..frames {
        buf.fill(Complex32::default());
        for k in 0..bins {
            let v = |c: usize| spec[(c * bins + k) * frames + f] * scale;
            let (l, r) = (Complex32::new(v(0), v(1)), Complex32::new(v(2), v(3)));
            if k == 0 || k == FFT / 2 {
                buf[k] = Complex32::new(l.re, r.re);
            } else {
                buf[k] = l + r * Complex32::I;
                buf[FFT - k] = l.conj() + r.conj() * Complex32::I;
            }
        }
        ifft.process(&mut buf);
        let s0 = (f * HOP + kind.first()) as isize - (FFT / 2) as isize;
        for (i, b) in buf.iter().enumerate() {
            let k = s0 + i as isize;
            if (0..len as isize).contains(&k) {
                let (k, w) = (k as usize, window[i]);
                out[k * 2] += b.re * w;
                out[k * 2 + 1] += b.im * w;
                sum[k] += w * w;
            }
        }
    }
    for (f, w) in out.as_chunks_mut::<2>().0.iter_mut().zip(&sum) {
        // De drums zijn geleerd met een vaste deling, ook aan de randen.
        let w = if kind == Kind::Drums { 1.5 } else { w.max(1e-4) };
        f[0] /= w;
        f[1] /= w;
    }
    out
}

/// Het hele geluid stuk voor stuk door een model; de stukken vloeien in elkaar over.
fn pass(m: &mut Model, x: &[f32], progress: &Progress, (from, to): (u32, u32)) -> anyhow::Result<[Vec<f32>; 4]> {
    let (frames, seg) = (x.len() / 2, m.kind.segment());
    // Half over elkaar klinkt het best, maar kost de processor minuten extra.
    let over = if m.gpu && m.kind == Kind::Song { seg / 2 } else { seg / 4 };
    let stride = seg - over;
    let chunks = frames.saturating_sub(over).div_ceil(stride).max(1);
    let mut out: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0f32; frames * 2]);
    let mut weight = vec![0.0f32; frames];
    let mut input = vec![0.0f32; seg * 2];
    for c in 0..chunks {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("");
        }
        progress.permille.store(from + (to - from) * c as u32 / chunks as u32, Ordering::Relaxed);
        let at = c * stride;
        let n = seg.min(frames - at);
        input.fill(0.0);
        input[..n * 2].copy_from_slice(&x[at * 2..(at + n) * 2]);
        if input.iter().all(|v| v.abs() < 1e-5) {
            weight[at..at + n].iter_mut().for_each(|w| *w += 1.0);
            continue;
        }
        let stems = m.run(&input)?;
        for i in 0..n {
            let up = if c > 0 && i < over { (i + 1) as f32 / over as f32 } else { 1.0 };
            let down = if c + 1 < chunks && i >= stride { (seg - i) as f32 / over as f32 } else { 1.0 };
            let w = up.min(down);
            weight[at + i] += w;
            for (o, s) in out.iter_mut().zip(&stems) {
                o[(at + i) * 2] += s[i * 2] * w;
                o[(at + i) * 2 + 1] += s[i * 2 + 1] * w;
            }
        }
    }
    for o in &mut out {
        for (f, w) in o.as_chunks_mut::<2>().0.iter_mut().zip(&weight) {
            f[0] /= w.max(1e-6);
            f[1] /= w.max(1e-6);
        }
    }
    progress.permille.store(to, Ordering::Relaxed);
    Ok(out)
}

/// Splits `stereo` (interleaved op `rate`).
pub fn split(stereo: &[f32], rate: u32, progress: &Progress) -> anyhow::Result<Split> {
    if !Extra::Split.ready() {
        bail!(t!("de AI om te splitsen is nog niet gedownload", "the splitting AI is not downloaded yet"));
    }
    let env = engine()?;
    let mix = resample_stereo(stereo, rate, RATE);
    if mix.len() < RATE as usize {
        bail!(t!("dit is te kort om te splitsen", "this is too short to split"));
    }
    // Volgorde van het model: drums, bas, rest, zang. De rest rekenen we zelf uit: wat overblijft. Zo gaat er
    // niets verloren en klinken alle sporen samen als het origineel.
    let song = pass(&mut Model::new(&env, Kind::Song, Extra::Split.file(2))?, &mix, progress, (0, 700))?;
    let [drums, bass, _, vocals] = song;
    let rest = (0..mix.len()).map(|i| mix[i] - drums[i] - bass[i] - vocals[i]).collect();
    drop(mix);
    let [kick, snare, hats, toms] = pass(&mut Model::new(&env, Kind::Drums, Extra::Split.file(3))?, &drums, progress, (700, 1000))?;
    Ok(Split { drums, bass, vocals, rest, kit: [kick, snare, hats, toms] })
}

/// Een bestand splitsen.
pub fn split_file(path: &Path, progress: &Progress) -> anyhow::Result<Split> {
    let a = crate::audio::decode_file(path).context(t!("kan het liedje niet lezen", "cannot read the song"))?;
    split(&a.samples, a.sample_rate, progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Geluid naar spectrogram en terug is weer hetzelfde geluid, links en rechts apart.
    #[test]
    fn sound_survives_the_way_into_the_model_and_back() {
        let mut plan = FftPlanner::<f32>::new();
        for kind in [Kind::Song, Kind::Drums] {
            let x: Vec<f32> = (0..kind.segment()).flat_map(|i| [(i as f32 * 0.05).sin() * 0.5, (i as f32 * 0.0311).cos() * 0.3]).collect();
            let window = kind.window();
            let (fft, ifft) = (plan.plan_fft_forward(FFT), plan.plan_fft_inverse(FFT));
            let spec = spectrum_of(&x, kind, &window, &*fft);
            let back = waves(&spec, kind, &window, &*ifft);
            let edge = FFT * 2;
            assert_eq!(back.len(), x.len());
            assert!(back[edge..x.len() - edge].iter().zip(&x[edge..]).all(|(a, b)| (a - b).abs() < 1e-3));
        }
    }

    /// Met het echte model: `PADPLAY_DATA_DIR=… PADPLAY_SONG=… cargo test --release -- --ignored splits_a_real_song`.
    #[test]
    #[ignore]
    fn splits_a_real_song() {
        let song = std::env::var("PADPLAY_SONG").expect("PADPLAY_SONG");
        let a = crate::audio::decode_file(Path::new(&song)).unwrap();
        let secs = std::env::var("PADPLAY_SECS").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(40);
        let from = if secs * a.sample_rate as usize >= a.frames() { 0 } else { a.frames() / 3 };
        let to = (from + secs * a.sample_rate as usize).min(a.frames());
        let part = &a.samples[from * 2..to * 2];
        let t = std::time::Instant::now();
        let s = split(part, a.sample_rate, &Progress::default()).unwrap();
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        println!("{:.0} s muziek in {:.1} s", (to - from) as f32 / a.sample_rate as f32, t.elapsed().as_secs_f32());
        let all = [("drums", &s.drums), ("bas", &s.bass), ("zang", &s.vocals), ("rest", &s.rest), ("kick", &s.kit[0]), ("snare", &s.kit[1]), ("hihat", &s.kit[2]), ("toms", &s.kit[3])];
        for (n, v) in all {
            println!("{n} {:.4}", rms(v));
            if let Ok(dir) = std::env::var("PADPLAY_OUT") {
                crate::audio::engine::write_wav(&Path::new(&dir).join(format!("{n}.wav")), RATE, v).unwrap();
            }
        }
        assert!(rms(&s.drums) > 0.001);
        // Kick, snare, hi-hat en toms zijn samen weer de drums.
        let left: Vec<f32> = (0..s.drums.len()).map(|i| s.drums[i] - s.kit.iter().map(|k| k[i]).sum::<f32>()).collect();
        assert!(rms(&left) < rms(&s.drums) * 0.2, "{} {}", rms(&left), rms(&s.drums));
    }
}
