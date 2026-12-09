//! Nabootsing van Ableton-audio-effecten uit geïmporteerde projecten.
//!
//! - [`EqBand`] / [`apply_eq`]: EQ Eight, vooraf toegepast op de klank (een EQ is lineair en
//!   tijdsinvariant, dus vooraf rekenen klinkt hetzelfde als live).
//! - [`SoundFx`] / [`apply_chain`]: Reverb, Delay, Saturator, volumeverloop en parallelle takken
//!   (sends naar returnsporen) vooraf in een klank, met staart.
//! - [`BusChain`]: wat er na het optellen van alle klanken gebeurt, zoals in Ableton: per stap een
//!   versterking en eventueel een Limiter (spoor, groep, master).
//!
//! Filters volgen de bekende "Audio EQ Cookbook"-formules (R. Bristow-Johnson); de limiter is een
//! eigen ontwerp met vooruitkijken (geen code van derden).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f64::consts::PI;

/// Eén band van EQ Eight. `mode` zoals in de keuzelijst van EQ Eight:
/// 0 = 48 dB low cut, 1 = 12 dB low cut, 2 = low shelf, 3 = bell, 4 = notch, 5 = high shelf,
/// 6 = 12 dB high cut, 7 = 48 dB high cut.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub mode: u8,
    pub freq: f32,
    /// dB (alleen voor shelf en bell).
    pub gain_db: f32,
    pub q: f32,
}

/// Eén EQ Eight: de actieve banden, de Scale-knop (1 = 100 %) en de uitgangsversterking (dB).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqDevice {
    pub bands: Vec<EqBand>,
    pub scale: f32,
    pub out_db: f32,
}

impl EqDevice {
    pub fn apply(&self, data: &mut [f32], rate: u32) {
        apply_eq(data, rate, &self.bands, self.scale, self.out_db);
    }

    /// Doet deze EQ iets?
    pub fn is_neutral(&self) -> bool {
        self.bands.iter().all(EqBand::is_neutral) && self.out_db.abs() < 0.01
    }
}

impl EqBand {
    /// Verandert deze band niets (bell of shelf op 0 dB)?
    pub fn is_neutral(&self) -> bool {
        matches!(self.mode, 2 | 3 | 5) && self.gain_db.abs() < 0.01
    }
}

/// Tweede-ordefilter (getransponeerde directe vorm II), per kanaal.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    s: [[f64; 2]; 2],
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0], s: [[0.0; 2]; 2] }
    }

    /// Filter volgens het cookbook. `kind`: 0 hoogdoorlaat, 1 laagdoorlaat, 2 low shelf, 3 bell,
    /// 4 notch, 5 high shelf.
    fn design(kind: u8, freq: f64, gain_db: f64, q: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * (freq / rate).clamp(1e-5, 0.49);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.0);
        match kind {
            0 => Self::new((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            1 => Self::new((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            2 => {
                let k = 2.0 * a.sqrt() * alpha;
                Self::new(
                    a * ((a + 1.0) - (a - 1.0) * cos + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - k),
                    (a + 1.0) + (a - 1.0) * cos + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - k,
                )
            }
            3 => Self::new(1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            4 => Self::new(1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            _ => {
                let k = 2.0 * a.sqrt() * alpha;
                Self::new(
                    a * ((a + 1.0) + (a - 1.0) * cos + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - k),
                    (a + 1.0) - (a - 1.0) * cos + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - k,
                )
            }
        }
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let s = &mut self.s[ch];
        let y = self.b[0] * x + s[0];
        s[0] = self.b[1] * x - self.a[0] * y + s[1];
        s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Q-waarden van een Butterworth-filter van de achtste orde (vier tweede-ordestappen).
const BUTTER8: [f64; 4] = [0.5098, 0.6013, 0.9000, 2.5629];

/// De filterstappen voor één band. Een 48 dB-filter wordt vier stappen; de Q van de band schaalt
/// de Butterworth-waarden (Q 0,71 = Butterworth). Dat laatste is een benadering.
fn stages(band: &EqBand, scale: f32, rate: u32) -> Vec<Biquad> {
    let rate = rate as f64;
    let (f, g, q) = (band.freq.clamp(10.0, 22_000.0) as f64, (band.gain_db * scale).clamp(-30.0, 30.0) as f64, band.q.clamp(0.1, 18.0) as f64);
    let steep = |kind: u8| BUTTER8.iter().map(|b| Biquad::design(kind, f, 0.0, b * q / std::f64::consts::FRAC_1_SQRT_2, rate)).collect();
    match band.mode {
        0 => steep(0),
        1 => vec![Biquad::design(0, f, 0.0, q, rate)],
        2 => vec![Biquad::design(2, f, g, q, rate)],
        3 => vec![Biquad::design(3, f, g, q, rate)],
        4 => vec![Biquad::design(4, f, 0.0, q, rate)],
        5 => vec![Biquad::design(5, f, g, q, rate)],
        6 => vec![Biquad::design(1, f, 0.0, q, rate)],
        _ => steep(1),
    }
}

/// EQ Eight op een stereobuffer (L, R afwisselend) toepassen. `scale` = de Scale-knop (1 = 100 %),
/// `out_db` = de uitgangsversterking.
pub fn apply_eq(data: &mut [f32], rate: u32, bands: &[EqBand], scale: f32, out_db: f32) {
    let mut filters: Vec<Biquad> = bands.iter().filter(|b| !b.is_neutral()).flat_map(|b| stages(b, scale, rate)).collect();
    let out = 10f32.powf(out_db / 20.0);
    for frame in data.as_chunks_mut::<2>().0 {
        for (ch, v) in frame.iter_mut().enumerate() {
            let mut x = *v as f64;
            for f in &mut filters {
                x = f.run(ch, x);
            }
            *v = x as f32 * out;
        }
    }
}

/// Instellingen van Ableton's Reverb, zoals ze in de set staan.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    /// Voorvertraging in ms.
    pub predelay_ms: f32,
    /// Galmtijd (RT60) in ms.
    pub decay_ms: f32,
    /// Ruimtegrootte (Ableton 0,22..500; 100 = standaard).
    pub size: f32,
    /// Dry/Wet 0..1.
    pub wet: f32,
    /// Lage tonen eruit vóór de galm (Hz), als Lo Cut aan staat.
    pub in_lowcut: Option<f32>,
    /// Hoge tonen eruit vóór de galm (Hz), als Hi Cut aan staat.
    pub in_hicut: Option<f32>,
    /// High shelf in de terugkoppeling: (frequentie, versterking 0..1 per rondgang).
    pub hi_shelf: Option<(f32, f32)>,
    /// Stereobreedte 0..1 (Ableton 0..120 %, hier begrensd op 100 %).
    pub width: f32,
}

/// Aantal vertragingslijnen in het galmnetwerk.
const FDN: usize = 8;
/// Lengtes (in ms bij grootte 100) van de lijnen: onderling ondeelbaar, zodat de galm niet zingt.
const FDN_MS: [f32; FDN] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.1, 73.9];

/// Galmnetwerk met acht teruggekoppelde vertragingslijnen (Householder-menging). Elke lijn
/// verzwakt zo dat het geheel na `decay_ms` 60 dB zachter is; een eenpolig filter maakt elke
/// rondgang boven de shelf-frequentie zachter, zoals de High-shelf van Ableton.
struct Fdn {
    lines: Vec<Vec<f32>>,
    pos: [usize; FDN],
    gain: [f32; FDN],
    lp: [f32; FDN],
    shelf: Option<(f32, f32)>,
}

impl Fdn {
    fn new(p: &ReverbParams, rate: u32) -> Self {
        let scale = (p.size.clamp(0.22, 500.0) / 100.0).powf(0.5);
        let rt = (p.decay_ms.clamp(200.0, 60_000.0) / 1000.0) as f64;
        let mut gain = [0.0; FDN];
        let lines: Vec<Vec<f32>> = FDN_MS
            .iter()
            .enumerate()
            .map(|(i, ms)| {
                let n = ((ms * scale / 1000.0 * rate as f32) as usize).max(8);
                gain[i] = 10f64.powf(-3.0 * n as f64 / (rt * rate as f64)) as f32;
                vec![0.0; n]
            })
            .collect();
        let shelf = p.hi_shelf.map(|(f, g)| ((-2.0 * std::f32::consts::PI * f.clamp(20.0, 20_000.0) / rate as f32).exp(), g.clamp(0.05, 1.0)));
        Self { lines, pos: [0; FDN], gain, lp: [0.0; FDN], shelf }
    }

    /// Eén frame: mono in, stereo uit.
    #[inline]
    fn run(&mut self, x: f32) -> (f32, f32) {
        let mut out = [0.0f32; FDN];
        for (i, o) in out.iter_mut().enumerate() {
            *o = self.lines[i][self.pos[i]];
        }
        let sum: f32 = out.iter().sum::<f32>() * (2.0 / FDN as f32);
        for i in 0..FDN {
            let mut v = (out[i] - sum) * self.gain[i];
            if let Some((a, g)) = self.shelf {
                // Laag deel blijft, hoog deel × g: een eenvoudige high shelf.
                self.lp[i] = v + a * (self.lp[i] - v);
                v = self.lp[i] + g * (v - self.lp[i]);
            }
            let line = &mut self.lines[i];
            line[self.pos[i]] = v + x;
            self.pos[i] += 1;
            if self.pos[i] >= line.len() {
                self.pos[i] = 0;
            }
        }
        let l = out[0] - out[2] + out[4] - out[6] + out[1] * 0.5;
        let r = out[1] - out[3] + out[5] - out[7] + out[0] * 0.5;
        (l, r)
    }
}

/// Ableton's Reverb vooraf toepassen op een stereobuffer (L, R afwisselend). Het resultaat is
/// langer dan de invoer: de galmstaart klinkt uit. Benadering: geen vroege reflecties, chorus of
/// Freeze; het galmnetwerk is een eigen ontwerp, niet gemeten tegen Ableton.
pub fn apply_reverb(data: &[f32], rate: u32, p: &ReverbParams) -> Vec<f32> {
    let frames = data.len() / 2;
    let pre = (p.predelay_ms.clamp(0.0, 250.0) / 1000.0 * rate as f32) as usize;
    let tail = ((p.decay_ms.clamp(200.0, 20_000.0) / 1000.0 * 1.1 * rate as f32) as usize).min(rate as usize * 12) + pre;
    let filters = |p: &ReverbParams| -> Vec<Biquad> {
        let mut f = Vec::new();
        if let Some(lo) = p.in_lowcut {
            f.push(Biquad::design(0, lo.clamp(20.0, 18_000.0) as f64, 0.0, 0.707, rate as f64));
        }
        if let Some(hi) = p.in_hicut {
            f.push(Biquad::design(1, hi.clamp(40.0, 20_000.0) as f64, 0.0, 0.707, rate as f64));
        }
        f
    };
    // Uitgangsniveau: zo dat de galm van ruis even luid is als de ruis zelf (energie van de
    // impulsrespons = 1), vóór de Dry/Wet-knop.
    let norm = {
        let mut fdn = Fdn::new(p, rate);
        let mut e = 0.0f64;
        for i in 0..tail {
            let (l, r) = fdn.run(if i == 0 { 1.0 } else { 0.0 });
            e += (l as f64 * l as f64 + r as f64 * r as f64) * 0.5;
        }
        if e > 1e-12 { (1.0 / e.sqrt()) as f32 } else { 0.0 }
    };
    let mut fdn = Fdn::new(p, rate);
    let mut flt = filters(p);
    let wet = p.wet.clamp(0.0, 1.0);
    let width = p.width.clamp(0.0, 1.0);
    let total = frames + tail;
    let mut delay = vec![0.0f32; pre.max(1)];
    let mut dpos = 0;
    let mut out = Vec::with_capacity(total * 2);
    for i in 0..total {
        let (dl, dr) = if i < frames { (data[i * 2], data[i * 2 + 1]) } else { (0.0, 0.0) };
        let mut x = (0.5 * (dl + dr)) as f64;
        for f in &mut flt {
            x = f.run(0, x);
        }
        let x = if pre > 0 {
            let y = delay[dpos];
            delay[dpos] = x as f32;
            dpos = (dpos + 1) % pre;
            y
        } else {
            x as f32
        };
        let (wl, wr) = fdn.run(x);
        let (wl, wr) = (wl * norm, wr * norm);
        let mid = 0.5 * (wl + wr);
        let (wl, wr) = (mid + (wl - mid) * width, mid + (wr - mid) * width);
        out.push(dl * (1.0 - wet) + wl * wet);
        out.push(dr * (1.0 - wet) + wr * wet);
    }
    // Stille staart afknippen.
    let last = out.as_chunks::<2>().0.iter().rposition(|f| f[0].abs().max(f[1].abs()) > 1e-4).map_or(frames, |i| (i + 1).max(frames));
    out.truncate(last * 2);
    out
}

/// Instellingen van Ableton's Delay (Live 10+, tag `Delay`) of Simple Delay (tag `CrossDelay`),
/// met de tijden al omgerekend naar ms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DelayParams {
    /// Vertraging links en rechts in ms.
    pub time_ms: [f32; 2],
    /// Terugkoppeling 0..0,95.
    pub feedback: f32,
    /// Dry/Wet 0..1.
    pub wet: f32,
    /// Ping-pong: de echo's wisselen tussen links en rechts.
    pub ping_pong: bool,
    /// Banddoorlaat in de echo's (en dus in elke terugkoppeling): (laag, hoog) in Hz.
    pub filter: Option<(f32, f32)>,
}

/// Ableton's Delay vooraf toepassen op een stereobuffer (L, R afwisselend), met staart tot de
/// echo's onder −80 dB zijn (hooguit 12 s). Eigen ontwerp: twee vertragingslijnen met
/// terugkoppeling; bij ping-pong gaat de invoer (mono) naar links en wisselt elke echo van kant.
/// Benadering: geen modulatie, geen overgang bij tijdwissels; niet gemeten tegen Ableton.
pub fn apply_delay(data: &[f32], rate: u32, p: &DelayParams) -> Vec<f32> {
    let frames = data.len() / 2;
    let len = |ms: f32| ((ms.clamp(1.0, 5000.0) / 1000.0 * rate as f32).round() as usize).max(1);
    let (nl, nr) = (len(p.time_ms[0]), len(p.time_ms[1]));
    let fb = p.feedback.clamp(0.0, 0.95);
    let round = if p.ping_pong { nl + nr } else { nl.max(nr) };
    // Aantal echo's tot −80 dB.
    let repeats = if fb > 1e-4 { ((1e-4f32).ln() / fb.ln()).ceil() as usize + 1 } else { 1 };
    let tail = (round * repeats).min(rate as usize * 12);
    let mut filters: Vec<Biquad> = p
        .filter
        .map(|(lo, hi)| vec![Biquad::design(0, lo.clamp(20.0, 18_000.0) as f64, 0.0, 0.707, rate as f64), Biquad::design(1, hi.clamp(40.0, 20_000.0) as f64, 0.0, 0.707, rate as f64)])
        .unwrap_or_default();
    let wet = p.wet.clamp(0.0, 1.0);
    let (mut ll, mut lr) = (vec![0.0f32; nl], vec![0.0f32; nr]);
    let (mut pl, mut pr) = (0usize, 0usize);
    let mut out = Vec::with_capacity((frames + tail) * 2);
    for i in 0..frames + tail {
        let (xl, xr) = if i < frames { (data[i * 2], data[i * 2 + 1]) } else { (0.0, 0.0) };
        let (yl, yr) = (ll[pl], lr[pr]);
        let (il, ir) = if p.ping_pong { (0.5 * (xl + xr) + fb * yr, fb * yl) } else { (xl + fb * yl, xr + fb * yr) };
        let (mut il, mut ir) = (il as f64, ir as f64);
        for f in &mut filters {
            il = f.run(0, il);
            ir = f.run(1, ir);
        }
        ll[pl] = il as f32;
        lr[pr] = ir as f32;
        pl = (pl + 1) % nl;
        pr = (pr + 1) % nr;
        out.push(xl * (1.0 - wet) + yl * wet);
        out.push(xr * (1.0 - wet) + yr * wet);
    }
    let last = out.as_chunks::<2>().0.iter().rposition(|f| f[0].abs().max(f[1].abs()) > 1e-4).map_or(frames, |i| (i + 1).max(frames));
    out.truncate(last * 2);
    out
}

/// Ableton's Saturator, eenvoudig: Drive (dB) erin, een vaste kromme, Output (dB) eruit, Dry/Wet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaturatorParams {
    pub drive_db: f32,
    /// `false`: zachte kromme (tanh; voor Analog Clip, Soft Sine, Medium en Hard Curve);
    /// `true`: harde begrenzing op 0 dBFS (Digital Clip).
    pub hard: bool,
    pub output_db: f32,
    pub wet: f32,
}

/// Saturator op een stereobuffer. Niet-lineair: per klank vooraf rekenen is niet gelijk aan op de
/// som van een spoor als klanken elkaar overlappen (benadering).
pub fn apply_saturator(data: &mut [f32], p: &SaturatorParams) {
    let drive = 10f32.powf(p.drive_db.clamp(-36.0, 36.0) / 20.0);
    let out = 10f32.powf(p.output_db.clamp(-36.0, 36.0) / 20.0);
    let wet = p.wet.clamp(0.0, 1.0);
    for v in data.iter_mut() {
        let x = *v * drive;
        let y = if p.hard { x.clamp(-1.0, 1.0) } else { x.tanh() };
        *v = *v * (1.0 - wet) + y * out * wet;
    }
}

/// Eén tak van een [`SoundFx::Split`]: de keten, dan `level` (lineair) en `pan` (−1..1, zoals
/// Ableton's panorama: de andere kant zachter).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    pub level: f32,
    #[serde(default)]
    pub pan: f32,
    pub chain: Vec<SoundFx>,
}

/// Een bewerking die vooraf in een klank gerekend wordt, in volgorde. Lineaire stappen (EQ, galm,
/// delay, versterking, takken) zijn gelijk aan Ableton op het hele spoor; de rest is benaderd.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SoundFx {
    Eq(EqDevice),
    Reverb(ReverbParams),
    Delay(DelayParams),
    Saturator(SaturatorParams),
    /// Vaste versterking (lineair), bijv. een Utility op een returnspoor.
    Gain(f32),
    /// Volumeverloop (fader-automatisering): (seconde vanaf het begin van de klank, factor),
    /// lineair ertussen; vóór het eerste en na het laatste punt blijft de waarde staan.
    GainEnvelope(Vec<(f32, f32)>),
    /// Parallelle stromen, opgeteld: bijv. de droge klank (met de effecten van de groep) plus
    /// sends naar returnsporen met hun eigen keten. De staart van de langste tak telt.
    Split(Vec<Branch>),
}

/// Waarde van een volumeverloop op tijd `t` (s).
fn envelope_at(points: &[(f32, f32)], t: f32) -> f32 {
    let Some(first) = points.first() else { return 1.0 };
    if t <= first.0 {
        return first.1;
    }
    for w in points.windows(2) {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        if t <= t1 {
            return if t1 - t0 > 1e-9 { v0 + (v1 - v0) * (t - t0) / (t1 - t0) } else { v1 };
        }
    }
    points.last().map_or(1.0, |p| p.1)
}

/// Een keten van [`SoundFx`] vooraf toepassen op een stereobuffer (L, R afwisselend). Het
/// resultaat kan langer zijn dan de invoer (staart van galm en echo's).
pub fn apply_chain(mut data: Vec<f32>, rate: u32, chain: &[SoundFx]) -> Vec<f32> {
    for fx in chain {
        data = match fx {
            SoundFx::Eq(e) => {
                e.apply(&mut data, rate);
                data
            }
            SoundFx::Reverb(p) => apply_reverb(&data, rate, p),
            SoundFx::Delay(p) => apply_delay(&data, rate, p),
            SoundFx::Saturator(p) => {
                apply_saturator(&mut data, p);
                data
            }
            SoundFx::Gain(g) => {
                data.iter_mut().for_each(|v| *v *= g);
                data
            }
            SoundFx::GainEnvelope(points) => {
                for (i, f) in data.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let g = envelope_at(points, i as f32 / rate as f32);
                    f[0] *= g;
                    f[1] *= g;
                }
                data
            }
            SoundFx::Split(branches) => {
                let mut sum: Vec<f32> = Vec::new();
                for b in branches {
                    let out = apply_chain(data.clone(), rate, &b.chain);
                    if sum.len() < out.len() {
                        sum.resize(out.len(), 0.0);
                    }
                    let pan = b.pan.clamp(-1.0, 1.0);
                    let (l, r) = (b.level * (1.0 - pan).min(1.0), b.level * (1.0 + pan).min(1.0));
                    for (s, o) in sum.as_chunks_mut::<2>().0.iter_mut().zip(out.as_chunks::<2>().0) {
                        s[0] += o[0] * l;
                        s[1] += o[1] * r;
                    }
                }
                sum
            }
        };
    }
    data
}

/// Instellingen van Ableton's Limiter (de Gain-knop zit in [`BusStage::gain`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimiterParams {
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub lookahead_ms: f32,
    /// Ableton's automatische release; PadPlay gebruikt dan de ingestelde release (benadering).
    pub auto_release: bool,
}

/// Eén stap na het optellen: eerst `gain` (lineair), dan eventueel een compressor en een limiter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusStage {
    pub gain: f32,
    pub limiter: Option<LimiterParams>,
    #[serde(default)]
    pub compressor: Option<CompressorParams>,
}

/// Instellingen van Ableton's Compressor (Peak-stand).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    /// Uitgangsversterking in dB (Gain plus automatische makeup).
    pub makeup_db: f32,
    /// 0..=1.
    pub dry_wet: f32,
}

impl CompressorParams {
    /// Statische kromme in dB: hoeveel dB eraf bij dit ingangsniveau (≤ 0), met zachte knie.
    pub fn reduction_db(&self, level_db: f32) -> f32 {
        let slope = 1.0 / self.ratio.max(1.0) - 1.0;
        let over = level_db - self.threshold_db;
        let w = self.knee_db.max(0.0);
        if w > 0.0 && 2.0 * over.abs() <= w {
            slope * (over + w / 2.0).powi(2) / (2.0 * w)
        } else if over > 0.0 {
            slope * over
        } else {
            0.0
        }
    }

    /// Ableton's automatische makeup is niet gedocumenteerd; aangenomen: een signaal op 0 dBFS
    /// komt er weer op 0 dBFS uit.
    pub fn auto_makeup_db(&self) -> f32 {
        -self.reduction_db(0.0)
    }
}

/// Feed-forward compressor op de piek van links/rechts (gekoppeld), log-envelop met attack en
/// release, zachte knie.
pub struct Compressor {
    p: CompressorParams,
    att: f32,
    rel: f32,
    /// Huidige verlaging in dB (≤ 0).
    env_db: f32,
    makeup: f32,
}

impl Compressor {
    pub fn new(p: CompressorParams, rate: u32) -> Self {
        let coef = |ms: f32| 1.0 - (-1.0 / (ms.clamp(0.01, 5000.0) / 1000.0 * rate as f32)).exp();
        Self { p, att: coef(p.attack_ms), rel: coef(p.release_ms), env_db: 0.0, makeup: 10f32.powf(p.makeup_db / 20.0) }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs()).max(1e-9);
        let target = self.p.reduction_db(20.0 * peak.log10());
        // Meer verlaging = attack, minder = release.
        let k = if target < self.env_db { self.att } else { self.rel };
        self.env_db += (target - self.env_db) * k;
        let g = 10f32.powf(self.env_db / 20.0) * self.makeup;
        let wet = self.p.dry_wet.clamp(0.0, 1.0);
        let mix = |x: f32| x * (1.0 - wet) + x * g * wet;
        (mix(l), mix(r))
    }
}

/// Begrenzer met vooruitkijken: komt nooit boven het plafond en zet de versterking al vóór een
/// piek omlaag (geen vervorming). Gekoppeld: links en rechts krijgen dezelfde versterking.
pub struct Limiter {
    ceil: f32,
    len: usize,
    delay: Vec<[f32; 2]>,
    pos: usize,
    min: VecDeque<(u64, f32)>,
    idx: u64,
    env: f32,
    rel: f32,
    boxed: Vec<f32>,
    box_sum: f64,
}

impl Limiter {
    pub fn new(p: LimiterParams, rate: u32) -> Self {
        let len = ((p.lookahead_ms.clamp(0.1, 50.0) / 1000.0 * rate as f32) as usize).max(1);
        let rel_s = p.release_ms.clamp(1.0, 5000.0) / 1000.0;
        Self {
            ceil: 10f32.powf(p.ceiling_db.clamp(-60.0, 0.0) / 20.0),
            len,
            delay: vec![[0.0; 2]; len],
            pos: 0,
            min: VecDeque::with_capacity(len + 2),
            idx: 0,
            env: 1.0,
            rel: 1.0 - (-1.0 / (rel_s * rate as f32)).exp(),
            boxed: vec![1.0; len],
            box_sum: len as f64,
        }
    }

    /// Vertraging in frames (het vooruitkijken).
    pub fn latency(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let need = if peak > self.ceil { self.ceil / peak } else { 1.0 };
        // Kleinste benodigde versterking over de laatste `len + 1` frames.
        while self.min.back().is_some_and(|&(_, v)| v >= need) {
            self.min.pop_back();
        }
        self.min.push_back((self.idx, need));
        while self.min.front().is_some_and(|&(i, _)| i + (self.len as u64) < self.idx) {
            self.min.pop_front();
        }
        let m = self.min.front().map(|&(_, v)| v).unwrap_or(1.0);
        // Meteen omlaag, langzaam terug (release); nooit boven wat nodig is.
        self.env = if m < self.env { m } else { self.env + (m - self.env) * self.rel };
        // Glad maken over het vooruitkijkvenster: de versterking is al laag als de piek eruit komt.
        let slot = (self.idx % self.len as u64) as usize;
        self.box_sum += self.env as f64 - self.boxed[slot] as f64;
        self.boxed[slot] = self.env;
        let g = (self.box_sum / self.len as f64) as f32;
        let out = self.delay[self.pos];
        self.delay[self.pos] = [l, r];
        self.pos = (self.pos + 1) % self.len;
        self.idx += 1;
        let c = self.ceil;
        ((out[0] * g).clamp(-c, c), (out[1] * g).clamp(-c, c))
    }
}

/// De hele keten na het optellen.
pub struct BusChain {
    stages: Vec<(f32, Option<Compressor>, Option<Limiter>)>,
}

impl BusChain {
    pub fn new(stages: &[BusStage], rate: u32) -> Self {
        Self { stages: stages.iter().map(|s| (s.gain, s.compressor.map(|p| Compressor::new(p, rate)), s.limiter.map(|p| Limiter::new(p, rate)))).collect() }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mut l, mut r) = (l, r);
        for (g, comp, lim) in &mut self.stages {
            l *= *g;
            r *= *g;
            if let Some(comp) = comp {
                (l, r) = comp.process(l, r);
            }
            if let Some(lim) = lim {
                (l, r) = lim.process(l, r);
            }
        }
        (l, r)
    }

    /// Totale vertraging in frames.
    #[allow(dead_code)]
    pub fn latency(&self) -> usize {
        self.stages.iter().filter_map(|(_, _, l)| l.as_ref().map(Limiter::latency)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const BW: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn sine(f: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .flat_map(|i| {
                let v = amp * (std::f32::consts::TAU * f * i as f32 / RATE as f32).sin();
                [v, v]
            })
            .collect()
    }

    fn rms_db(v: &[f32]) -> f32 {
        let tail = &v[v.len() / 2..];
        let p = tail.iter().map(|x| (x * x) as f64).sum::<f64>() / tail.len() as f64;
        10.0 * p.log10() as f32
    }

    fn eq_db(f: f32, bands: &[EqBand]) -> f32 {
        let mut s = sine(f, 24_000, 0.5);
        let before = rms_db(&s);
        apply_eq(&mut s, RATE, bands, 1.0, 0.0);
        rms_db(&s) - before
    }

    /// De EQ Eight uit Bilewater (pagina 2–7, keten "Sample").
    fn bilewater() -> Vec<EqBand> {
        vec![
            EqBand { mode: 0, freq: 2665.65, gain_db: 0.0, q: 0.3949 },
            EqBand { mode: 3, freq: 200.0, gain_db: 0.0, q: BW },
            EqBand { mode: 3, freq: 1000.0, gain_db: 0.0, q: BW },
            EqBand { mode: 5, freq: 10886.36, gain_db: -6.57, q: BW },
        ]
    }

    #[test]
    fn eq_bands_shape_the_spectrum() {
        // Bell op 0 dB verandert niets.
        assert!(eq_db(1000.0, &[EqBand { mode: 3, freq: 1000.0, gain_db: 0.0, q: 1.0 }]).abs() < 0.01);
        // Bell +6 dB op de middenfrequentie.
        assert!((eq_db(1000.0, &[EqBand { mode: 3, freq: 1000.0, gain_db: 6.0, q: 1.0 }]) - 6.0).abs() < 0.2);
        // High shelf −6,57 dB: ver erboven bijna de volle verzwakking, ver eronder niets.
        let shelf = [EqBand { mode: 5, freq: 10886.36, gain_db: -6.57, q: BW }];
        assert!((eq_db(20_000.0, &shelf) + 6.57).abs() < 0.8, "{}", eq_db(20_000.0, &shelf));
        assert!(eq_db(500.0, &shelf).abs() < 0.1);
        // 48 dB low cut: twee octaven eronder minstens 80 dB weg, ruim erboven bijna niets.
        let cut = [EqBand { mode: 0, freq: 1000.0, gain_db: 0.0, q: BW }];
        assert!(eq_db(250.0, &cut) < -80.0, "{}", eq_db(250.0, &cut));
        assert!(eq_db(8000.0, &cut).abs() < 0.3);
        // Bilewater: lage tonen weg; boven de knik veel minder verzwakt. Hoe de lage Q (0,39) de
        // knik in Ableton precies rondt, is niet gemeten; hier alleen de grove vorm.
        let b = bilewater();
        assert!(eq_db(300.0, &b) < -60.0);
        let mid = eq_db(6000.0, &b);
        assert!((-12.0..0.5).contains(&mid), "{mid}");
        assert!(eq_db(6000.0, &b) > eq_db(2000.0, &b) + 10.0);
    }

    fn params() -> LimiterParams {
        LimiterParams { ceiling_db: -0.3, release_ms: 300.0, lookahead_ms: 3.0, auto_release: true }
    }

    #[test]
    fn limiter_never_exceeds_the_ceiling() {
        let mut lim = Limiter::new(params(), RATE);
        let ceil = 10f32.powf(-0.3 / 20.0);
        let mut seed = 1u32;
        let mut max = 0.0f32;
        for i in 0..96_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            let x = noise * if (i / 4000) % 2 == 0 { 3.0 } else { 0.2 };
            let (l, r) = lim.process(x, -x);
            max = max.max(l.abs()).max(r.abs());
        }
        assert!(max <= ceil + 1e-6, "{max}");
    }

    #[test]
    fn limiter_leaves_quiet_audio_alone_and_recovers() {
        let mut lim = Limiter::new(params(), RATE);
        let delay = lim.latency();
        assert_eq!(delay, 144);
        let input: Vec<f32> = (0..1000).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
        let out: Vec<f32> = input.iter().map(|&x| lim.process(x, x).0).collect();
        for i in delay..1000 {
            assert!((out[i] - input[i - delay]).abs() < 1e-6);
        }
        // Na een harde piek komt de versterking binnen een paar keer de releasetijd terug.
        lim.process(4.0, 4.0);
        for _ in 0..(RATE as usize * 2) {
            lim.process(0.1, 0.1);
        }
        let (l, _) = lim.process(0.1, 0.1);
        assert!((l - 0.1).abs() < 0.002, "{l}");
    }

    fn reverb(decay_ms: f32, wet: f32) -> ReverbParams {
        ReverbParams { predelay_ms: 10.0, decay_ms, size: 100.0, wet, in_lowcut: None, in_hicut: None, hi_shelf: Some((4500.0, 0.7)), width: 1.0 }
    }

    #[test]
    fn reverb_rings_out_for_about_its_decay_time() {
        let mut input = vec![0.0f32; 2 * 4800];
        input[0] = 1.0;
        input[1] = 1.0;
        let out = apply_reverb(&input, RATE, &reverb(2000.0, 1.0));
        assert!(out.len() > input.len(), "de staart komt erbij");
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.5));
        let level = |a: f32, b: f32| -> f32 {
            let s = &out[(a * RATE as f32) as usize * 2..((b * RATE as f32) as usize * 2).min(out.len())];
            (s.iter().map(|x| (x * x) as f64).sum::<f64>() / s.len().max(1) as f64).sqrt() as f32
        };
        let early = level(0.1, 0.2);
        let late = level(1.0, 1.1);
        // In 0,9 s zakt een galm van 2 s ongeveer 27 dB; ruime marge voor de vorm van het netwerk.
        let drop = 20.0 * (late / early).log10();
        assert!((-40.0..-15.0).contains(&drop), "{drop} dB");
        // Voorvertraging: de eerste 10 ms is stil.
        assert!(out[..(RATE as usize / 200) * 2].iter().all(|x| x.abs() < 1e-6));
    }

    #[test]
    fn reverb_dry_wet_keeps_the_dry_sound() {
        let input = sine(440.0, 4800, 0.5);
        let dry = apply_reverb(&input, RATE, &reverb(1000.0, 0.0));
        for (a, b) in input.iter().zip(&dry) {
            assert!((a - b).abs() < 1e-6);
        }
        // Met een beetje galm blijft het droge signaal het grootste deel, en is de galm even luid
        // als het origineel (genormaliseerd) bij 100 % nat.
        let all_wet = apply_reverb(&input, RATE, &reverb(1000.0, 1.0));
        let rms = |v: &[f32]| (v.iter().map(|x| (x * x) as f64).sum::<f64>() / v.len() as f64).sqrt();
        let ratio = rms(&all_wet[2400 * 2..4800 * 2]) / rms(&input[2400 * 2..]);
        assert!((0.3..3.0).contains(&ratio), "{ratio}");
    }

    fn impulse(frames: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; frames * 2];
        v[0] = 1.0;
        v[1] = 1.0;
        v
    }

    #[test]
    fn delay_repeats_with_feedback_and_rings_out() {
        // 100 ms, terugkoppeling 0,5, volledig nat: echo's op 100, 200, 300 ms met 1, ½, ¼.
        let p = DelayParams { time_ms: [100.0, 100.0], feedback: 0.5, wet: 1.0, ping_pong: false, filter: None };
        let out = apply_delay(&impulse(480), RATE, &p);
        let at = |ms: usize| out[ms * 48 * 2];
        assert!(out[0].abs() < 1e-6, "geen droog signaal bij 100 % nat");
        assert!((at(100) - 1.0).abs() < 1e-6 && (at(200) - 0.5).abs() < 1e-6 && (at(300) - 0.25).abs() < 1e-6);
        // Staart tot de echo's onder −80 dB zijn: 0,5^14 ≈ −84 dB, dus ruim een seconde.
        assert!(out.len() / 2 > RATE as usize, "{}", out.len());
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        // Dry/Wet 0: de klank blijft gelijk en er komt geen staart bij.
        let dry = apply_delay(&impulse(480), RATE, &DelayParams { wet: 0.0, ..p });
        assert_eq!(dry, impulse(480));
    }

    #[test]
    fn ping_pong_delay_alternates_sides() {
        let p = DelayParams { time_ms: [50.0, 50.0], feedback: 0.5, wet: 1.0, ping_pong: true, filter: None };
        let out = apply_delay(&impulse(10), RATE, &p);
        let frame = |ms: usize| (out[ms * 48 * 2], out[ms * 48 * 2 + 1]);
        // Mono in: eerste echo links (½ + ½ = 1), de tweede rechts met de terugkoppeling.
        assert_eq!(frame(50), (1.0, 0.0));
        assert_eq!(frame(100), (0.0, 0.5));
        assert_eq!(frame(150), (0.25, 0.0));
    }

    #[test]
    fn delay_filter_takes_low_tones_out_of_the_echoes() {
        let p = DelayParams { time_ms: [10.0, 10.0], feedback: 0.0, wet: 1.0, ping_pong: false, filter: Some((500.0, 8000.0)) };
        let low = apply_delay(&sine(60.0, 24_000, 0.5), RATE, &p);
        let mid = apply_delay(&sine(2000.0, 24_000, 0.5), RATE, &p);
        assert!(rms_db(&low[..48_000]) < rms_db(&mid[..48_000]) - 15.0);
    }

    #[test]
    fn saturator_rounds_off_loud_peaks() {
        let p = SaturatorParams { drive_db: 12.0, hard: false, output_db: 0.0, wet: 1.0 };
        let mut v = vec![0.01f32, 0.5, -2.0];
        apply_saturator(&mut v, &p);
        // Zacht signaal: vrijwel ×4 (12 dB); luid signaal: nooit boven 1.
        assert!((v[0] - 0.0398).abs() < 1e-3, "{v:?}");
        assert!(v[1] < 1.0 && v[1] > 0.9 && v[2] >= -1.0 && v[2] < -0.99);
        let mut h = vec![3.0f32, 0.2];
        apply_saturator(&mut h, &SaturatorParams { drive_db: 0.0, hard: true, output_db: -6.0, wet: 1.0 });
        assert!((h[0] - 0.501).abs() < 1e-3 && (h[1] - 0.1002).abs() < 1e-3, "{h:?}");
    }

    #[test]
    fn split_adds_a_return_branch_to_the_dry_sound() {
        // Droog (tak 1) + een send op −6 dB naar een return met 100 % natte delay, uiterst rechts.
        let delay = DelayParams { time_ms: [20.0, 20.0], feedback: 0.0, wet: 1.0, ping_pong: false, filter: None };
        let chain = [SoundFx::Split(vec![Branch { level: 1.0, pan: 0.0, chain: Vec::new() }, Branch { level: 0.5, pan: 1.0, chain: vec![SoundFx::Delay(delay)] }])];
        let out = apply_chain(impulse(10), RATE, &chain);
        assert_eq!((out[0], out[1]), (1.0, 1.0), "droog ongewijzigd");
        let i = 20 * 48 * 2;
        assert_eq!((out[i], out[i + 1]), (0.0, 0.5), "echo alleen rechts, op het send-niveau");
        assert!(out.len() > 20 * 48 * 2, "de staart van de return-tak telt");
    }

    #[test]
    fn gain_envelope_follows_the_fader_line() {
        let data = vec![1.0f32; 2 * 48_000];
        let out = apply_chain(data, RATE, &[SoundFx::GainEnvelope(vec![(0.25, 1.0), (0.75, 0.0)])]);
        let at = |s: f32| out[(s * RATE as f32) as usize * 2];
        assert_eq!(at(0.1), 1.0);
        assert!((at(0.5) - 0.5).abs() < 1e-3);
        assert_eq!(at(0.9), 0.0);
        // Gewone versterking en een lege keten.
        assert_eq!(apply_chain(vec![0.5, 0.5], RATE, &[SoundFx::Gain(0.5)]), vec![0.25, 0.25]);
        assert_eq!(apply_chain(vec![0.5, 0.5], RATE, &[]), vec![0.5, 0.5]);
    }

    /// De Compressor uit Alone: drempel 0 dB, ratio 2, knie 6 dB, attack 2 ms, release 50 ms.
    fn alone_compressor() -> CompressorParams {
        let mut p = CompressorParams { threshold_db: 0.0, ratio: 2.0, attack_ms: 2.0, release_ms: 50.0, knee_db: 6.0, makeup_db: 0.0, dry_wet: 1.0 };
        p.makeup_db = p.auto_makeup_db();
        p
    }

    #[test]
    fn compressor_follows_its_static_curve_with_a_soft_knee() {
        let p = alone_compressor();
        // Ver onder de knie: niets eraf; midden in de knie: kwart van de helling × halve knie.
        assert_eq!(p.reduction_db(-12.0), 0.0);
        assert!((p.reduction_db(0.0) - (-0.375)).abs() < 1e-4);
        // Boven de knie: (niveau − drempel) × (1/ratio − 1).
        assert!((p.reduction_db(6.0) - (-3.0)).abs() < 1e-4);
        // Een stil signaal blijft na de makeup (0,375 dB) vrijwel gelijk; een luid signaal wordt zachter.
        let mut c = Compressor::new(p, RATE);
        let mut quiet = (0.0, 0.0);
        for _ in 0..RATE {
            quiet = c.process(0.1, 0.1);
        }
        assert!((20.0 * (quiet.0 / 0.1f32).log10() - 0.375).abs() < 0.01, "{quiet:?}");
        let mut c = Compressor::new(p, RATE);
        let mut loud = (0.0, 0.0);
        for _ in 0..RATE {
            loud = c.process(2.0, 2.0);
        }
        // 2,0 ≈ +6,02 dB: ruim 3 dB eraf, 0,375 dB erbij.
        let expected = p.reduction_db(20.0 * 2.0f32.log10()) + p.makeup_db;
        assert!((expected - (-2.635)).abs() < 0.01, "{expected}");
        assert!((20.0 * (loud.0 / 2.0f32).log10() - expected).abs() < 0.01, "{loud:?}");
    }

    #[test]
    fn chain_applies_gain_before_the_limiter() {
        let p = params();
        let mut c = BusChain::new(&[BusStage { gain: 10f32.powf(3.0 / 20.0), limiter: Some(p), compressor: None }, BusStage { gain: 0.5, limiter: None, compressor: None }], RATE);
        assert_eq!(c.latency(), 144);
        let mut last = (0.0, 0.0);
        for _ in 0..500 {
            last = c.process(0.2, 0.2);
        }
        assert!((last.0 - 0.2 * 1.4125 * 0.5).abs() < 1e-3, "{last:?}");
    }
}
