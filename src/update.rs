//! Updates via GitHub Releases.
//!
//! De releases staan in de publieke repo [`REPO`], met `padplay.exe` (en eventueel
//! `padplay.exe.sha256`). Bij het opstarten vraagt PadPlay de laatste
//! release op. Is die nieuwer dan deze versie, dan toont de app een knop. Die downloadt de nieuwe
//! exe naast de huidige, controleert hem, wisselt de bestanden om en start opnieuw.
//!
//! Voor het internet gebruikt PadPlay `curl.exe` uit Windows zelf (sinds Windows 10 ingebouwd):
//! geen eigen netwerkcode, geen sleutels of tokens.

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Publieke repo met de broncode en de releases.
pub const REPO: &str = "ONCExDEV/padplay";
/// Naam van het bestand in een release.
const ASSET: &str = "padplay.exe";
/// Startargument van een nieuwe versie die op het afsluiten van de oude moet wachten.
pub const AFTER_UPDATE: &str = "--after-update";
/// Grootste exe die gedownload wordt.
const MAX_SIZE: u64 = 300 * 1024 * 1024;

/// Versie van deze build.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// "v1.2.3" of "1.2.3" → (1, 2, 3). Ontbrekende delen tellen als 0; iets anders dan cijfers
/// (bijv. "-beta") breekt het lezen af.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().transpose().ok()?.unwrap_or(0);
    let patch = parts.next().transpose().ok()?.unwrap_or(0);
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Is `tag` nieuwer dan `current`?
pub fn is_newer(tag: &str, current: &str) -> bool {
    match (parse_version(tag), parse_version(current)) {
        (Some(t), Some(c)) => t > c,
        _ => false,
    }
}

/// Een release die nieuwer is dan deze versie.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub url: String,
    pub size: u64,
    /// Adres van `padplay.exe.sha256`, als de release dat heeft.
    pub sha256_url: Option<String>,
}

/// De laatste release lezen uit het antwoord van de GitHub-API. `None` als die niet nieuwer is
/// of geen `padplay.exe` heeft.
pub fn release_from_json(json: &str, current: &str) -> anyhow::Result<Option<Release>> {
    let v: serde_json::Value = serde_json::from_str(json).context(t!("onbekend antwoord van GitHub", "unknown answer from GitHub"))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).context(t!("release zonder versie", "release without a version"))?;
    if v.get("draft").and_then(|d| d.as_bool()) == Some(true) || v.get("prerelease").and_then(|d| d.as_bool()) == Some(true) || !is_newer(tag, current) {
        return Ok(None);
    }
    let assets = v.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let find = |name: &str| assets.iter().find(|a| a.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(name)));
    let Some(exe) = find(ASSET) else { return Ok(None) };
    let url = exe.get("browser_download_url").and_then(|u| u.as_str()).context(t!("release zonder downloadadres", "release without a download address"))?;
    if !url.starts_with("https://github.com/") {
        bail!(t!("onverwacht downloadadres", "unexpected download address"));
    }
    let size = exe.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
    if size == 0 || size > MAX_SIZE {
        bail!(t!("onverwachte bestandsgrootte", "unexpected file size"));
    }
    let sha256_url = find(&format!("{ASSET}.sha256")).and_then(|a| a.get("browser_download_url")).and_then(|u| u.as_str()).filter(|u| u.starts_with("https://github.com/")).map(str::to_string);
    Ok(Some(Release { tag: tag.to_string(), url: url.to_string(), size, sha256_url }))
}

/// `curl.exe` van Windows zelf (niet via PATH, zodat geen ander programma met die naam start).
fn curl() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("curl.exe")
}

fn command(args: &[&str]) -> Command {
    let mut cmd = Command::new(curl());
    // Een algemene naam: GitHub vraagt een User-Agent, er gaat geen persoonlijke informatie mee.
    cmd.args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--user-agent", "PadPlay-updater"]).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Een groot bestand ophalen naar `dest`, zonder erop te wachten (voor `download.rs`). Groter dan
/// `size` wordt het nooit.
pub fn curl_download(url: &str, dest: &Path, size: u64) -> anyhow::Result<std::process::Child> {
    let (target, max) = (dest.to_string_lossy().into_owned(), size.to_string());
    let mut cmd = command(&["--retry", "2", "--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &max, "--output", &target, url]);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    cmd.spawn().context(t!("curl.exe van Windows niet gevonden", "curl.exe of Windows not found"))
}

fn run_curl(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let out = command(args).output().context(t!("curl.exe van Windows niet gevonden", "curl.exe of Windows not found"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", err.trim().lines().last().unwrap_or(t!("download mislukt", "download failed")));
    }
    Ok(out.stdout)
}

/// Kijken of er een nieuwere release is. `Ok(None)`: geen update (of de repo bestaat nog niet).
pub fn check() -> anyhow::Result<Option<Release>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = match run_curl(&["--max-time", "15", "--header", "Accept: application/vnd.github+json", &url]) {
        Ok(b) => b,
        // 404: nog geen release of geen publieke repo; dat is geen fout voor de gebruiker.
        Err(e) if e.to_string().contains("404") => return Ok(None),
        Err(e) => return Err(e),
    };
    release_from_json(&String::from_utf8_lossy(&body), current())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Eerste 64 hex-tekens uit een `.sha256`-bestand ("<hash>  padplay.exe" of alleen de hash).
fn parse_sha256(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?.to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

/// Downloaden naar `<exe>.new` naast de huidige exe en controleren (grootte, SHA-256 als de
/// release die heeft, en of het een Windows-programma is).
pub fn download(release: &Release, exe: &Path) -> anyhow::Result<PathBuf> {
    let new = exe.with_extension("exe.new");
    let _ = std::fs::remove_file(&new);
    let target = new.to_string_lossy().into_owned();
    run_curl(&["--max-time", "600", "--output", &target, &release.url])?;
    let check = || -> anyhow::Result<()> {
        let bytes = std::fs::read(&new).context(t!("download niet gevonden", "download not found"))?;
        if bytes.len() as u64 != release.size {
            bail!(tf!("download onvolledig ({} van {} bytes)", "the download is incomplete ({} of {} bytes)", bytes.len(), release.size));
        }
        if !bytes.starts_with(b"MZ") {
            bail!(t!("download is geen Windows-programma", "the download is not a Windows program"));
        }
        if let Some(url) = &release.sha256_url {
            let text = run_curl(&["--max-time", "30", url])?;
            let want = parse_sha256(&String::from_utf8_lossy(&text)).context(t!("onleesbaar controlebestand", "unreadable checksum file"))?;
            if sha256_hex(&bytes) != want {
                bail!(t!("controlegetal klopt niet; update niet geïnstalleerd", "the checksum does not match; the update was not installed"));
            }
        }
        Ok(())
    };
    if let Err(e) = check() {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    Ok(new)
}

/// De nieuwe exe op de plek van de huidige zetten. Windows staat toe dat een lopend programma
/// hernoemd wordt: de huidige wordt `<exe>.old` (opgeruimd bij de volgende start). Lukt de tweede
/// stap niet, dan komt de oude terug.
pub fn swap(exe: &Path, new: &Path) -> anyhow::Result<()> {
    if crate::util::ai_home().is_some() {
        bail!(t!("de AI werkt PadPlay niet bij", "the AI does not update PadPlay"));
    }
    let old = exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).context(t!("kan de huidige versie niet opzij zetten (geen schrijfrechten in de map?)", "cannot move the current version aside (no write access to the folder?)"))?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e).context(t!("kan de nieuwe versie niet plaatsen; de oude blijft", "cannot put the new version in place; the old one stays"));
    }
    Ok(())
}

/// De (nieuwe) exe starten; die wacht tot deze afgesloten is.
pub fn relaunch(exe: &Path) -> anyhow::Result<()> {
    if crate::util::ai_home().is_some() {
        bail!(t!("het venster van de AI start niet zelf opnieuw", "the AI window does not restart itself"));
    }
    Command::new(exe).arg(AFTER_UPDATE).spawn().context(t!("kan de nieuwe versie niet starten", "cannot start the new version"))?;
    Ok(())
}

/// Bij het opstarten: een achtergebleven `.old` of half gedownloade `.new` opruimen.
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
        let _ = std::fs::remove_file(exe.with_extension("exe.new"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10"), Some((0, 10, 0)));
        assert_eq!(parse_version("v2.0.0-beta"), Some((2, 0, 0)));
        assert_eq!(parse_version("nieuw"), None);
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("latest", "0.1.0"));
    }

    #[test]
    fn release_json_needs_a_newer_tag_and_the_exe() {
        let json = |tag: &str, assets: &str| format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[{assets}]}}"#);
        let exe = r#"{"name":"padplay.exe","size":1234,"browser_download_url":"https://github.com/ONCExDEV/padplay/releases/download/v0.2.0/padplay.exe"}"#;
        let sum = r#"{"name":"padplay.exe.sha256","size":80,"browser_download_url":"https://github.com/ONCExDEV/padplay/releases/download/v0.2.0/padplay.exe.sha256"}"#;
        let r = release_from_json(&json("v0.2.0", &format!("{exe},{sum}")), "0.1.0").unwrap().unwrap();
        assert_eq!((r.tag.as_str(), r.size), ("v0.2.0", 1234));
        assert!(r.sha256_url.is_some());
        assert_eq!(release_from_json(&json("v0.1.0", exe), "0.1.0").unwrap(), None);
        assert_eq!(release_from_json(&json("v0.2.0", sum), "0.1.0").unwrap(), None);
        let elsewhere = exe.replace("https://github.com/", "https://example.com/");
        assert!(release_from_json(&json("v0.2.0", &elsewhere), "0.1.0").is_err());
        let pre = json("v0.2.0", exe).replace(r#""prerelease":false"#, r#""prerelease":true"#);
        assert_eq!(release_from_json(&pre, "0.1.0").unwrap(), None);
    }

    #[test]
    fn sha256_file_is_read_with_or_without_a_name() {
        let h = "a".repeat(64);
        assert_eq!(parse_sha256(&format!("{h}  padplay.exe\n")), Some(h.clone()));
        assert_eq!(parse_sha256(&h.to_uppercase()), Some(h));
        assert_eq!(parse_sha256("kapot"), None);
    }

    #[test]
    fn swap_puts_the_new_exe_in_place_and_keeps_the_old_aside() {
        let dir = std::env::temp_dir().join(format!("padplay-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("padplay.exe");
        std::fs::write(&exe, b"oud").unwrap();
        let new = exe.with_extension("exe.new");
        std::fs::write(&new, b"nieuw").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"nieuw");
        assert_eq!(std::fs::read(exe.with_extension("exe.old")).unwrap(), b"oud");
        assert!(!new.exists());
        // Zonder nieuwe exe: de oude blijft staan.
        assert!(swap(&exe, &new).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"nieuw");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
