//! Optionele onderdelen: downloads die PadPlay pas ophaalt als je erom vraagt.
//!
//! Elk bestand staat hier met een vast adres, een vaste grootte en een vast controlegetal
//! (SHA-256). Klopt er iets niet, dan wordt het weggegooid en niet gebruikt. PadPlay werkt ook
//! zonder deze onderdelen; ze maken alleen iets beter of mooier.

use crate::util;
use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Een optioneel onderdeel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extra {
    /// Liedjes splitsen in drums, bas, zang en de rest.
    Split,
    /// 128 instrumenten en echte drumstellen.
    Instruments,
}

/// Eén download van een onderdeel.
struct Part {
    url: &'static str,
    sha256: &'static str,
    size: u64,
    /// Waar het terechtkomt (onder de gegevensmap).
    dir: &'static str,
    /// De bestanden die eruit komen: (naam, plek in de ZIP). Zonder plek is de download zelf het bestand.
    files: &'static [(&'static str, Option<&'static str>)],
}

const AI_DIR: &str = "onderdelen/splitsen";

const SPLIT: [Part; 3] = [
    Part {
        url: "https://files.pythonhosted.org/packages/60/53/2bd2696fac19cf8ca55496a0bcfe431f3aff9579eabbb0e231dc238acf6f/onnxruntime_directml-1.24.4-cp313-cp313-win_amd64.whl",
        sha256: "2f1031cb2281e5b27cca9efe0b9399317c7286e4d226f7a79d4ab79bbd94d19e",
        size: 25_112_253,
        dir: AI_DIR,
        files: &[("onnxruntime.dll", Some("onnxruntime/capi/onnxruntime.dll")), ("DirectML.dll", Some("onnxruntime/capi/DirectML.dll"))],
    },
    Part {
        url: "https://github.com/ONCExDEV/padplay/releases/download/ai-1/liedje.onnx",
        sha256: "bfe020c762f69f3c1a957e52233373124bea9d5817e83f6d9392733e937ab30e",
        size: 108_473_505,
        dir: AI_DIR,
        files: &[("liedje.onnx", None)],
    },
    Part {
        url: "https://github.com/ONCExDEV/padplay/releases/download/ai-1/drums.onnx",
        sha256: "893b5768b678ddf8fc0736769ee487ffa03cfa2b3b52f0b6aa6ecb6c19944250",
        size: 167_906_573,
        dir: AI_DIR,
        files: &[("drums.onnx", None)],
    },
];

const INSTRUMENTS: [Part; 1] = [Part {
    url: "https://github.com/mrbumpy409/GeneralUser-GS/raw/97049183643d5fc5a9322a69c5b09efb667c6c3a/GeneralUser-GS.sf2",
    sha256: "9575028c7a1f589f5770fccc8cff2734566af40cd26ed836944e9a5152688cfe",
    size: 32_319_396,
    dir: "soundfonts",
    files: &[("GeneralUser-GS.sf2", None)],
}];

/// Bestanden van de AI van voor versie 0.11. Niets gebruikt ze nog.
const OLD: [&str; 2] = ["onderdelen/onnxruntime.dll", "onderdelen/splitsen.onnx"];

/// De vorige AI opruimen (180 MB).
pub fn remove_old() {
    remove_old_at(&util::data_dir());
}

fn remove_old_at(root: &Path) {
    for f in OLD {
        let _ = std::fs::remove_file(root.join(f));
    }
}

impl Part {
    fn paths(&self) -> impl Iterator<Item = PathBuf> {
        let dir = util::data_dir().join(self.dir);
        self.files.iter().map(move |f| dir.join(f.0))
    }

    fn partial(&self) -> PathBuf {
        util::data_dir().join(self.dir).join(format!("{}.part", self.files[0].0))
    }

    fn ready(&self) -> bool {
        self.paths().all(|p| p.is_file())
    }
}

impl Extra {
    pub const ALL: [Extra; 2] = [Extra::Split, Extra::Instruments];

    pub fn name(self) -> &'static str {
        match self {
            Extra::Split => t!("AI om liedjes te splitsen", "AI that splits songs"),
            Extra::Instruments => t!("Instrumenten en drumstellen", "Instruments and drum kits"),
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Extra::Split => t!("Haalt een liedje uit elkaar in kick, snare, hi-hat, toms, bas, zang en de rest.", "Takes a song apart into kick, snare, hi-hat, toms, bass, vocals and the rest."),
            Extra::Instruments => t!("Piano, strijkers, gitaar, blazers en echte drumstellen voor de Looper.", "Piano, strings, guitar, brass and real drum kits for the Looper."),
        }
    }

    /// Waar het vandaan komt en onder welke licentie.
    pub fn origin(self) -> &'static str {
        match self {
            Extra::Split => t!("SCNet en DrumSep (MIT) met ONNX Runtime (MIT) en DirectML (Microsoft)", "SCNet and DrumSep (MIT) with ONNX Runtime (MIT) and DirectML (Microsoft)"),
            Extra::Instruments => t!("GeneralUser GS (vrij te gebruiken)", "GeneralUser GS (free to use)"),
        }
    }

    fn parts(self) -> &'static [Part] {
        match self {
            Extra::Split => &SPLIT,
            Extra::Instruments => &INSTRUMENTS,
        }
    }

    /// Te downloaden bytes.
    pub fn size(self) -> u64 {
        self.parts().iter().map(|p| p.size).sum()
    }

    /// Staat alles klaar?
    pub fn ready(self) -> bool {
        self.parts().iter().all(Part::ready)
    }

    /// Pad van het zoveelste bestand.
    pub fn file(self, i: usize) -> PathBuf {
        self.parts().iter().flat_map(Part::paths).nth(i).unwrap_or_default()
    }

    /// Weghalen om ruimte te maken.
    pub fn remove(self) -> std::io::Result<()> {
        for p in self.parts().iter().flat_map(Part::paths).filter(|p| p.exists()) {
            std::fs::remove_file(p)?;
        }
        Ok(())
    }
}

/// Een lopende download.
pub struct Job {
    pub extra: Extra,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: crossbeam_channel::Receiver<anyhow::Result<()>>,
}

impl Job {
    /// Beginnen op een eigen thread. `wake` wordt aangeroepen als er iets te zien is.
    pub fn start(extra: Extra, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (d, c) = (done.clone(), cancel.clone());
        std::thread::spawn(move || {
            let r = fetch(extra, &d, &c, &wake);
            let _ = tx.send(r);
            wake();
        });
        Self { extra, done, cancel, rx }
    }

    /// 0..1
    pub fn fraction(&self) -> f32 {
        (self.done.load(Ordering::Relaxed) as f64 / self.extra.size().max(1) as f64).min(1.0) as f32
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Klaar? `Err` met een lege tekst = zelf gestopt.
    pub fn poll(&self) -> Option<anyhow::Result<()>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!(t!("het downloaden stopte onverwacht", "the download stopped unexpectedly")))),
        }
    }
}

fn fetch(extra: Extra, done: &AtomicU64, cancel: &AtomicBool, wake: &dyn Fn()) -> anyhow::Result<()> {
    let mut before = 0u64;
    for p in extra.parts() {
        if !p.ready() {
            std::fs::create_dir_all(util::data_dir().join(p.dir))?;
            let part = p.partial();
            let r = fetch_part(p, &part, before, done, cancel, wake);
            let _ = std::fs::remove_file(&part);
            r?;
        }
        before += p.size;
        done.store(before, Ordering::Relaxed);
        wake();
    }
    Ok(())
}

fn fetch_part(p: &Part, part: &Path, before: u64, done: &AtomicU64, cancel: &AtomicBool, wake: &dyn Fn()) -> anyhow::Result<()> {
    let _ = std::fs::remove_file(part);
    let mut child = crate::update::curl_download(p.url, part, p.size)?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("");
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let mut err = String::new();
                if let Some(mut s) = child.stderr.take() {
                    let _ = s.read_to_string(&mut err);
                }
                bail!("{} ({})", t!("downloaden lukte niet", "the download failed"), err.trim().lines().last().unwrap_or(t!("geen verbinding", "no connection")));
            }
            break;
        }
        let n = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        done.store(before + n.min(p.size), Ordering::Relaxed);
        wake();
        std::thread::sleep(Duration::from_millis(120));
    }
    if sha256_file(part)? != p.sha256 {
        bail!(t!("het bestand klopt niet met het controlegetal en is weggegooid", "the file does not match its checksum and was thrown away"));
    }
    for (dest, (_, inside)) in p.paths().zip(p.files) {
        let Some(name) = inside else {
            std::fs::rename(part, &dest)?;
            continue;
        };
        // Eerst helemaal uitpakken, dan pas op zijn plek: nooit een half bestand.
        let tmp = dest.with_extension("new");
        let mut zip = zip::ZipArchive::new(std::fs::File::open(part)?).context(t!("onleesbaar archief", "unreadable archive"))?;
        let mut from = zip.by_name(name).context(t!("archief mist een onderdeel", "the archive is incomplete"))?;
        let mut to = std::fs::File::create(&tmp)?;
        std::io::copy(&mut from, &mut to)?;
        drop(to);
        std::fs::rename(&tmp, &dest)?;
    }
    Ok(())
}

fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut f = std::fs::File::open(path).context(t!("download niet gevonden", "download not found"))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Grootte voor op het scherm: "183 MB".
pub fn fmt_size(bytes: u64) -> String {
    if bytes < 1_000_000_000 {
        return format!("{} MB", (bytes as f64 / 1e6).round().max(1.0));
    }
    let gb = format!("{:.1} GB", bytes as f64 / 1e9);
    if crate::i18n::english() { gb } else { gb.replace('.', ",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_pinned() {
        for e in Extra::ALL {
            for p in e.parts() {
                assert!(p.url.starts_with("https://"), "{}", p.url);
                assert_eq!(p.sha256.len(), 64, "{}", p.url);
                assert!(p.files.len() == 1 || p.files.iter().all(|f| f.1.is_some()), "meer bestanden kan alleen uit een ZIP");
                assert!(p.size > 1_000_000);
            }
        }
        assert_eq!(fmt_size(182_310_573), "182 MB");
        assert_eq!(fmt_size(1_340_000_000), "1,3 GB");
    }

    #[test]
    fn the_previous_ai_goes_and_the_rest_stays() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(AI_DIR)).unwrap();
        for f in OLD.into_iter().chain(["onderdelen/splitsen/liedje.onnx", "onderdelen/anders.txt"]) {
            std::fs::write(d.path().join(f), b"x").unwrap();
        }
        remove_old_at(d.path());
        remove_old_at(d.path());
        assert!(OLD.iter().all(|f| !d.path().join(f).exists()));
        assert!(d.path().join("onderdelen/splitsen/liedje.onnx").exists() && d.path().join("onderdelen/anders.txt").exists());
    }

    /// Haalt echt op: `PADPLAY_DATA_DIR=… cargo test --release -- --ignored fetch_split`.
    #[test]
    #[ignore]
    fn fetch_split() {
        let job = Job::start(Extra::Split, || {});
        loop {
            if let Some(r) = job.poll() {
                r.expect("download");
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(Extra::Split.ready());
    }
}
