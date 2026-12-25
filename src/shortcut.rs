//! De snelkoppeling van PadPlay in de kleur van je thema. Het pictogram in het programma zelf ligt vast;
//! een snelkoppeling mag naar een eigen pictogram wijzen.

use crate::{logo, util};
use std::path::{Path, PathBuf};

/// Pictogrambestand voor deze kleuren. Elke kleur heeft een eigen naam: Windows onthoudt pictogrammen per
/// bestand en zou anders de oude kleur blijven tonen.
fn icon_path(dir: &Path, (accent, tile): ([u8; 3], [u8; 3])) -> PathBuf {
    let hex = |c: [u8; 3]| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    dir.join(format!("padplay-{}-{}.ico", hex(accent), hex(tile)))
}

fn icon_dir() -> PathBuf {
    util::data_dir().join("pictogram")
}

/// Heeft de snelkoppeling deze kleuren al?
pub fn is_current(colors: ([u8; 3], [u8; 3])) -> bool {
    icon_path(&icon_dir(), colors).is_file()
}

/// Elke snelkoppeling naar deze PadPlay krijgt het logo in deze kleuren; staat er geen op het bureaublad,
/// dan komt die erbij.
#[cfg(windows)]
pub fn update(colors: ([u8; 3], [u8; 3])) -> anyhow::Result<()> {
    if util::ai_home().is_some() {
        anyhow::bail!(t!("dit hoort niet bij de map van de AI", "this is not part of the AI's folder"));
    }
    let exe = std::env::current_exe()?;
    // Op een eigen draad: het venster gebruikt COM op zijn eigen manier.
    std::thread::spawn(move || {
        win::with_com(|| {
            let desktop = win::folder(&win::DESKTOP)?;
            let pinned = win::folder(&win::ROAMING)?.join("Microsoft/Internet Explorer/Quick Launch/User Pinned/TaskBar");
            win::update_in(&desktop, &[win::folder(&win::PROGRAMS)?, pinned], &exe, &icon_dir(), colors)
        })
    })
    .join()
    .map_err(|_| anyhow::anyhow!(t!("Windows gaf geen antwoord", "Windows did not answer")))?
}

#[cfg(not(windows))]
pub fn update(_: ([u8; 3], [u8; 3])) -> anyhow::Result<()> {
    anyhow::bail!("Windows")
}

#[cfg(windows)]
mod win {
    use super::{Path, PathBuf, icon_path, logo};
    use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, ShellLink,
    };
    use windows::core::{GUID, HSTRING, Interface};

    pub const DESKTOP: GUID = FOLDERID_Desktop;
    pub const PROGRAMS: GUID = FOLDERID_Programs;
    pub const ROAMING: GUID = FOLDERID_RoamingAppData;

    pub fn with_com<T>(f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
        // SAFETY: deze draad is van ons; elke geslaagde start krijgt precies één einde.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        let out = f();
        // SAFETY: hoort bij de start hierboven; `f` heeft al zijn verwijzingen losgelaten.
        unsafe { CoUninitialize() };
        out
    }

    pub fn folder(id: &GUID) -> anyhow::Result<PathBuf> {
        // SAFETY: Windows geeft een tekst terug die wij daarna vrijgeven.
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
            let text = p.to_string();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(PathBuf::from(text?))
        }
    }

    fn new_link() -> anyhow::Result<IShellLinkW> {
        // SAFETY: COM is gestart op deze draad (zie `with_com`).
        Ok(unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? })
    }

    fn open(path: &Path) -> anyhow::Result<(IShellLinkW, PathBuf)> {
        let link = new_link()?;
        let mut buf = [0u16; 1024];
        // SAFETY: de buffer blijft leven tijdens de aanroep en zijn lengte gaat mee.
        unsafe {
            link.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
            link.GetPath(&mut buf, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0)?;
        }
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Ok((link, PathBuf::from(String::from_utf16_lossy(&buf[..n]))))
    }

    #[cfg(test)]
    pub fn target(path: &Path) -> Option<PathBuf> {
        open(path).ok().map(|x| x.1)
    }

    fn save(link: &IShellLinkW, path: &Path, icon: &Path) -> anyhow::Result<()> {
        let name = HSTRING::from(path);
        // SAFETY: alle teksten blijven leven tijdens de aanroepen.
        unsafe {
            link.SetIconLocation(&HSTRING::from(icon), 0)?;
            link.cast::<IPersistFile>()?.Save(&name, true)?;
            SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(name.as_ptr() as *const _), None);
        }
        Ok(())
    }

    pub fn update_in(desktop: &Path, others: &[PathBuf], exe: &Path, icons: &Path, colors: ([u8; 3], [u8; 3])) -> anyhow::Result<()> {
        std::fs::create_dir_all(icons)?;
        let icon = icon_path(icons, colors);
        // Pas op zijn plek als alles gelukt is: aan dit bestand ziet de app dat de snelkoppeling klopt.
        let fresh = !icon.is_file();
        std::fs::write(&icon, logo::ico_in(&[16, 20, 24, 32, 40, 48, 64, 128, 256], colors.0, colors.1))?;
        let run = || -> anyhow::Result<()> {
            // Kort (RUNNER~1) of lang geschreven: het gaat om hetzelfde bestand.
            let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase();
            let mine = real(exe);
            let same = |t: &Path| real(t) == mine;
            let mut on_desktop = false;
            for dir in std::iter::once(desktop).chain(others.iter().map(PathBuf::as_path)) {
                let deep = if dir == desktop { 1 } else { 3 };
                let links = walkdir::WalkDir::new(dir).max_depth(deep).into_iter().flatten().map(walkdir::DirEntry::into_path);
                for path in links.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))) {
                    let Ok((link, to)) = open(&path) else { continue };
                    if same(&to) {
                        save(&link, &path, &icon)?;
                        on_desktop |= dir == desktop;
                    }
                }
            }
            if !on_desktop {
                // Wijst "PadPlay" al ergens anders heen, dan blijft die staan.
                let free = (1..).map(|i| desktop.join(if i == 1 { "PadPlay.lnk".to_string() } else { format!("PadPlay {i}.lnk") })).find(|p| !p.exists());
                let link = new_link()?;
                // SAFETY: de teksten blijven leven tijdens de aanroepen.
                unsafe {
                    link.SetPath(&HSTRING::from(exe))?;
                    link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
                }
                save(&link, &free.unwrap_or_else(|| desktop.join("PadPlay.lnk")), &icon)?;
            }
            Ok(())
        };
        if let Err(e) = run() {
            if fresh {
                let _ = std::fs::remove_file(&icon);
            }
            return Err(e);
        }
        // De vorige kleuren zijn nergens meer voor nodig.
        for old in std::fs::read_dir(icons)?.flatten().map(|e| e.path()).filter(|p| *p != icon && p.extension().is_some_and(|e| e == "ico")) {
            let _ = std::fs::remove_file(old);
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_to_this_padplay_follow_your_colour_and_others_stay() {
        let dir = tempfile::tempdir().unwrap();
        let d = |n: &str| {
            let p = dir.path().join(n);
            std::fs::create_dir_all(&p).unwrap();
            p
        };
        let (desktop, menu, icons, home) = (d("bureaublad"), d("menu"), d("pictogram"), d("app"));
        let (exe, other) = (home.join("padplay.exe"), home.join("anders.exe"));
        std::fs::write(&exe, "").unwrap();
        std::fs::write(&other, "").unwrap();
        // Hetzelfde programma, anders geschreven: Windows bewaart in de snelkoppeling zijn eigen schrijfwijze.
        let exe = home.join("..").join("app").join("padplay.exe");
        let count = |p: &Path| std::fs::read_dir(p).unwrap().count();
        let (lime, pink) = (([198, 242, 78], [17, 19, 23]), ([255, 120, 200], [17, 19, 23]));
        win::with_com(|| {
            win::update_in(&desktop, std::slice::from_ref(&menu), &exe, &icons, lime)?;
            let link = desktop.join("PadPlay.lnk");
            assert_eq!(win::target(&link).unwrap().file_name(), exe.file_name());
            std::fs::copy(&link, menu.join("Mijn drums.lnk"))?;
            // Een tweede keer: dezelfde snelkoppelingen, een andere kleur.
            win::update_in(&desktop, std::slice::from_ref(&menu), &exe, &icons, pink)?;
            assert_eq!((count(&desktop), count(&menu), count(&icons)), (1, 1, 1));
            let wide: Vec<u8> = "padplay-ff78c8".encode_utf16().flat_map(u16::to_le_bytes).collect();
            for l in [link.clone(), menu.join("Mijn drums.lnk")] {
                assert!(std::fs::read(&l)?.windows(wide.len()).any(|w| w == wide), "{l:?}");
            }
            // Van een ander programma: die blijft, en PadPlay komt ernaast.
            let before = std::fs::read(&link)?;
            win::update_in(&desktop, &[], &other, &icons, pink)?;
            assert_eq!((count(&desktop), std::fs::read(&link)? == before), (2, true));
            Ok(())
        })
        .unwrap();
    }
}
