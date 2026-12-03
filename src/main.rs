// In release geen zwart consolevenster naast de app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod audio;
mod config;
mod device;
mod game;
mod lights;
mod song;
mod ui;
mod util;

use eframe::egui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 2 && args[1] == "--analyze" {
        cli_analyze(&args[2..]);
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PadPlay – Launchpad covers")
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
}

/// Klein regenboog-raster als vensterpictogram.
fn app_icon() -> egui::IconData {
    let n = 32u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (cx, cy) = (x % 8, y % 8);
            let inside = cx >= 1 && cy >= 1;
            let h = ((x / 8 + y / 8) as f32) / 8.0;
            let c = device::Rgb::hsv(h, 0.85, 1.0);
            if inside {
                rgba.extend_from_slice(&[c.r, c.g, c.b, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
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
