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

/// Eén bestand van een onderdeel.
struct Part {
    url: &'static str,
    sha256: &'static str,
    size: u64,
    /// Waar het terechtkomt (onder de gegevensmap).
    dir: &'static str,
    file: &'static str,
    /// Het bestand zit in een ZIP: dit deel eruit halen, de rest weggooien.
    inside: Option<&'static str>,
}

const SPLIT: [Part; 2] = [
    Part {
        url: "https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/onnxruntime-1.32.0-cp313-cp313-win_amd64.whl",
        sha256: "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d",
        size: 16_697_937,
        dir: "onderdelen",
        file: "onnxruntime.dll",
        inside: Some("onnxruntime/capi/onnxruntime.dll"),
    },
    Part {
        url: "https://huggingface.co/StemSplitio/htdemucs-onnx/resolve/d54ed9eb60e258ea82131c6ee14578628816456a/htdemucs_fp16weights.onnx",
        sha256: "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
        size: 165_612_636,
        dir: "onderdelen",
        file: "splitsen.onnx",
        inside: None,
    },
];

const INSTRUMENTS: [Part; 1] = [Part {
    url: "https://github.com/mrbumpy409/GeneralUser-GS/raw/97049183643d5fc5a9322a69c5b09efb667c6c3a/GeneralUser-GS.sf2",
    sha256: "9575028c7a1f589f5770fccc8cff2734566af40cd26ed836944e9a5152688cfe",
    size: 32_319_396,
    dir: "soundfonts",
    file: "GeneralUser-GS.sf2",
    inside: None,
}];

impl Part {
    fn path(&self) -> PathBuf {
        util::data_dir().join(self.dir).join(self.file)
    }

    fn partial(&self) -> PathBuf {
        util::data_dir().join(self.dir).join(format!("{}.part", self.file))
    }
}

impl Extra {
    pub const ALL: [Extra; 2] = [Extra::Split, Extra::Instruments];

    pub fn name(self) -> &'static str {
        match self {
            Extra::Split => "AI om liedjes te splitsen",
            Extra::Instruments => "Instrumenten en drumstellen",
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Extra::Split => "Haalt een liedje uit elkaar in drums, bas, zang en de rest. Werkt daarna zonder internet, op je eigen computer.",
            Extra::Instruments => "Piano, strijkers, gitaar, blazers en echte drumstellen voor de Looper.",
        }
    }

    /// Waar het vandaan komt en onder welke licentie.
    pub fn origin(self) -> &'static str {
        match self {
            Extra::Split => "Demucs (MIT) met ONNX Runtime (MIT)",
            Extra::Instruments => "GeneralUser GS (vrij te gebruiken)",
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
        self.parts().iter().all(|p| p.path().is_file())
    }

    /// Pad van het zoveelste bestand.
    pub fn file(self, i: usize) -> PathBuf {
        self.parts()[i].path()
    }

    /// Weghalen om ruimte te maken.
    pub fn remove(self) -> std::io::Result<()> {
        for p in self.parts() {
            if p.path().exists() {
                std::fs::remove_file(p.path())?;
            }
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
            Err(_) => Some(Err(anyhow::anyhow!("het downloaden stopte onverwacht"))),
        }
    }
}

fn fetch(extra: Extra, done: &AtomicU64, cancel: &AtomicBool, wake: &dyn Fn()) -> anyhow::Result<()> {
    let mut before = 0u64;
    for p in extra.parts() {
        let dest = p.path();
        if !dest.is_file() {
            if let Some(dir) = dest.parent() {
                std::fs::create_dir_all(dir)?;
            }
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
                bail!("downloaden lukte niet ({})", err.trim().lines().last().unwrap_or("geen verbinding"));
            }
            break;
        }
        let n = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        done.store(before + n.min(p.size), Ordering::Relaxed);
        wake();
        std::thread::sleep(Duration::from_millis(120));
    }
    if sha256_file(part)? != p.sha256 {
        bail!("het bestand klopt niet met het controlegetal en is weggegooid");
    }
    let dest = p.path();
    match p.inside {
        None => std::fs::rename(part, &dest)?,
        Some(name) => {
            // Eerst helemaal uitpakken, dan pas op zijn plek: nooit een half bestand.
            let tmp = dest.with_extension("new");
            let mut zip = zip::ZipArchive::new(std::fs::File::open(part)?).context("onleesbaar archief")?;
            let mut from = zip.by_name(name).context("archief mist een onderdeel")?;
            let mut to = std::fs::File::create(&tmp)?;
            std::io::copy(&mut from, &mut to)?;
            drop(to);
            std::fs::rename(&tmp, &dest)?;
        }
    }
    Ok(())
}

fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut f = std::fs::File::open(path).context("download niet gevonden")?;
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
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9).replace('.', ",") } else { format!("{} MB", (bytes as f64 / 1e6).round().max(1.0)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_pinned() {
        for e in Extra::ALL {
            for p in e.parts() {
                assert!(p.url.starts_with("https://"), "{}", p.url);
                assert_eq!(p.sha256.len(), 64, "{}", p.file);
                assert!(p.size > 1_000_000);
            }
        }
        assert_eq!(fmt_size(182_310_573), "182 MB");
        assert_eq!(fmt_size(1_340_000_000), "1,3 GB");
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
