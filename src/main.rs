// Nooit een zwart consolevenster naast de app (ook niet bij `cargo run`).
// Alleen `--analyze` koppelt zich aan de console van waaruit hij gestart is.
#![windows_subsystem = "windows"]

#[macro_use]
mod i18n;
mod analysis;
mod audio;
mod backup;
mod config;
mod crash;
mod device;
mod download;
mod game;
mod lights;
#[allow(dead_code)] // `ico` gebruikt alleen build.rs
mod logo;
mod mcp;
mod mix;
mod project;
mod samples;
mod shortcut;
mod song;
mod ui;
mod update;
mod util;
mod video;

use eframe::egui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 2 && args[1] == "--analyze" {
        attach_console();
        cli_analyze(&args[2..]);
        return;
    }
    if args.len() > 2 && args[1] == "--compat-report" {
        attach_console();
        let code = cli_compat(&args[2..]);
        std::process::exit(code);
    }
    if args.get(1).is_some_and(|arg| arg == "--replay-project") {
        attach_console();
        std::process::exit(project::replay::cli(&args[2..]));
    }
    if args.get(1).is_some_and(|arg| arg == "--capture-midi") {
        attach_console();
        std::process::exit(project::capture::cli(&args[2..]));
    }
    if args.get(1).is_some_and(|arg| arg == "--mcp") {
        std::process::exit(mcp::serve(&args[2..]));
    }
    // Het venster dat de AI bedient: zelfde app, eigen map, los van de Launchpad.
    let ai = args.get(1).is_some_and(|arg| arg == ui::remote::ARG);
    if ai {
        util::enter_ai_home(mcp::env::beside(&util::data_dir()));
        ui::remote::set_sound(args.iter().any(|a| a == ui::remote::SOUND));
    }
    // Maar één PadPlay tegelijk: twee vensters zouden elkaars bibliotheek en instellingen overschrijven.
    let lock_path = util::data_dir().join("padplay.lock");
    let Ok(lock) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path) else {
        return;
    };
    // Net bijgewerkt: de oude versie sluit nog af; even op het slot wachten.
    let after_update = args.iter().any(|a| a == update::AFTER_UPDATE);
    let mut locked = lock.try_lock().is_ok();
    if !locked && after_update {
        for _ in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if lock.try_lock().is_ok() {
                locked = true;
                break;
            }
        }
    }
    if !locked && ai {
        std::process::exit(ui::remote::BUSY);
    }
    if !locked {
        focus_existing(TITLE);
        return;
    }
    i18n::set(config::Config::first_language(std::fs::read(config::Config::path()).ok().as_deref()));
    crash::watch();
    if !ai {
        update::cleanup();
        download::remove_old();
    }
    backup::finish_at_start();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if ai { t!("PadPlay van de AI", "PadPlay for the AI") } else { TITLE })
            .with_active(!ai)
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 620.0])
            .with_drag_and_drop(true)
            .with_icon(std::sync::Arc::new(app_icon())),
        centered: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("PadPlay", options, Box::new(|cc| Ok(Box::new(ui::App::new(cc))))) {
        eprintln!("{}: {e}", t!("PadPlay kon niet starten", "PadPlay could not start"));
    }
    drop(lock);
}

/// In elke taal hetzelfde: hieraan herkent een tweede start het venster dat al open is.
const TITLE: &str = "PadPlay – Launchpad covers";

/// Het venster dat al open is naar voren halen.
#[cfg(windows)]
fn focus_existing(title: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
    }
    const SW_RESTORE: i32 = 9;
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is een geldige, met 0 afgesloten UTF-16-string die blijft leven tijdens de aanroep;
    // de andere aanroepen krijgen alleen het venster-handvat dat Windows zelf teruggaf.
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd != 0 {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
fn focus_existing(_title: &str) {}

/// Een venster-app heeft geen console; voor `--analyze` lenen we die van de terminal.
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: eenvoudige Win32-aanroep zonder pointers.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

/// Vensterpictogram: hetzelfde logo als het icoon in de .exe (zie `logo.rs`).
fn app_icon() -> egui::IconData {
    logo_icon((logo::ACCENT, logo::TILE))
}

/// Het logo in de kleuren van je thema, voor het venster en de taakbalk.
fn logo_icon((accent, tile): ([u8; 3], [u8; 3])) -> egui::IconData {
    let n = 128;
    egui::IconData { rgba: logo::tinted(n, accent, tile), width: n, height: n }
}

/// `padplay --compat-report <map of project…> [--out <map>] [--baseline <json>] [--library <map>] [--no-decode]`
///
/// `--library` bewaart de omgezette projecten (`<id>/project.json`) om ze daarna te bekijken.
///
/// Lichtte alle projecten door (import, samples, virtuele Launchpad, Automatisch) en schrijft
/// `compat-report.json` en `compat-report.md`. Met `--baseline` wordt vergeleken met een eerdere
/// meting; bij een regressie is de exitcode 2.
fn cli_compat(args: &[String]) -> i32 {
    let mut inputs = Vec::new();
    let mut out = std::path::PathBuf::from("compat-report");
    let mut baseline: Option<std::path::PathBuf> = None;
    let mut decode = true;
    let mut keep: Option<std::path::PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" if i + 1 < args.len() => {
                out = args[i + 1].clone().into();
                i += 1;
            }
            "--baseline" if i + 1 < args.len() => {
                baseline = Some(args[i + 1].clone().into());
                i += 1;
            }
            "--library" if i + 1 < args.len() => {
                keep = Some(args[i + 1].clone().into());
                i += 1;
            }
            "--no-decode" => decode = false,
            a => inputs.push(std::path::PathBuf::from(a)),
        }
        i += 1;
    }
    let mut paths = Vec::new();
    for p in &inputs {
        paths.extend(project::diagnose::find_projects(p));
    }
    if paths.is_empty() {
        println!("Geen projecten gevonden.");
        return 1;
    }
    println!("{} project(en) doorlichten (gesimuleerd, zonder hardware)…", paths.len());
    let mut report = project::diagnose::run_batch(&paths, decode, keep.as_deref(), &mut |i, n, name| println!("[{}/{n}] {name}", i + 1));
    if let Some(b) = &baseline {
        match util::load_json::<project::diagnose::BatchReport>(b) {
            Some(old) => report.regressions = project::diagnose::regressions(&old, &report),
            None => println!("Vorige meting {} niet leesbaar; geen vergelijking.", b.display()),
        }
    }
    if let Err(e) = std::fs::create_dir_all(&out) {
        println!("Kan {} niet maken: {e}", out.display());
        return 1;
    }
    let json = serde_json::to_string_pretty(&report).unwrap_or_default();
    let _ = std::fs::write(out.join("compat-report.json"), json);
    let _ = std::fs::write(out.join("compat-report.md"), project::diagnose::to_markdown(&report));
    for p in &report.projects {
        println!("  {:45} {}", if p.title.is_empty() { &p.source } else { &p.title }, p.status);
    }
    println!("{} oorzaak/oorzaken. Rapport: {}", report.root_causes.len(), out.display());
    if !report.regressions.is_empty() {
        println!("REGRESSIES:");
        for r in &report.regressions {
            println!("  {r}");
        }
        return 2;
    }
    0
}

/// `padplay --analyze bestand…` : analyse in de terminal (handig om te testen).
fn cli_analyze(files: &[String]) {
    for p in files {
        let t = std::time::Instant::now();
        match audio::decode_file(std::path::Path::new(p)) {
            Ok(a) => {
                let dec = t.elapsed();
                let an = analysis::analyze(&a);
                let ana = t.elapsed() - dec;
                println!(
                    "{p}\n  duur {:.1}s  rate {}  decode {:?}  analyse {:?}\n  bpm {:.2}  tellen {}  maten {}  fase {}",
                    a.duration(),
                    a.sample_rate,
                    dec,
                    ana,
                    an.bpm,
                    an.beats.len(),
                    an.bars.len(),
                    an.downbeat_phase
                );
                for s in &an.sections {
                    println!("    maat {:3}-{:3} ({:6.1}s) label {} {:8} energie {:.2}", s.start_bar, s.end_bar, an.bars[s.start_bar], s.label, s.name, s.energy);
                }
                for d in song::Difficulty::ALL {
                    let m = song::map::generate(&an, d);
                    println!("  {:9} {} stukjes, {} pads, {} pagina's", d.name(), m.slices.len(), m.groups.len(), m.pages);
                }
            }
            Err(e) => println!("{p}: FOUT {e}"),
        }
    }
}
