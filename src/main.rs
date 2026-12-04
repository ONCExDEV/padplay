// Nooit een zwart consolevenster naast de app (ook niet bij `cargo run`).
// Alleen `--analyze` koppelt zich aan de console van waaruit hij gestart is.
#![windows_subsystem = "windows"]

mod analysis;
mod audio;
mod beat;
mod config;
mod device;
mod game;
mod lights;
mod piano;
mod project;
mod smf;
mod song;
mod ui;
mod util;

use eframe::egui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 2 && args[1] == "--analyze" {
        attach_console();
        cli_analyze(&args[2..]);
        return;
    }
    // Maar één PadPlay tegelijk: twee vensters zouden elkaars bibliotheek en instellingen overschrijven.
    let lock_path = util::data_dir().join("padplay.lock");
    let Ok(lock) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path) else {
        return;
    };
    if lock.try_lock().is_err() {
        focus_existing(TITLE);
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 620.0])
            .with_drag_and_drop(true)
            .with_icon(std::sync::Arc::new(app_icon())),
        centered: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("PadPlay", options, Box::new(|cc| Ok(Box::new(ui::App::new(cc))))) {
        eprintln!("PadPlay kon niet starten: {e}");
    }
    drop(lock);
}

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

/// Vensterpictogram: 2×2 afgeronde pads, één in de accentkleur.
fn app_icon() -> egui::IconData {
    let n = 64u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    let cell = 28.0f32;
    let gap = 8.0f32;
    let radius = 7.0f32;
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut px = [0u8, 0, 0, 0];
            for k in 0..4u32 {
                let ox = (k % 2) as f32 * (cell + gap);
                let oy = (k / 2) as f32 * (cell + gap);
                // Afstand tot een afgeronde rechthoek.
                let qx = ((fx - ox - cell / 2.0).abs() - (cell / 2.0 - radius)).max(0.0);
                let qy = ((fy - oy - cell / 2.0).abs() - (cell / 2.0 - radius)).max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() - radius;
                let alpha = (0.5 - dist).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    let c = if k == 0 { [52u8, 211, 153] } else { [235u8, 236, 240] };
                    px = [c[0], c[1], c[2], (alpha * 255.0) as u8];
                }
            }
            rgba.extend_from_slice(&px);
        }
    }
    egui::IconData { rgba, width: n, height: n }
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
                    println!(
                        "    maat {:3}-{:3} ({:6.1}s) label {} {:8} energie {:.2}",
                        s.start_bar, s.end_bar, an.bars[s.start_bar], s.label, s.name, s.energy
                    );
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
