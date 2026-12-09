//! Automatische compatibiliteitsdiagnose over een hele verzameling Launchpad-projecten.
//!
//! `padplay --compat-report <map of bestanden…> [--out <map>] [--baseline <json>]`
//!
//! Per project:
//! 1. importeren in een tijdelijke bibliotheek (de echte bibliotheek blijft onaangeroerd);
//! 2. alle samples decoderen (controleert of elk bestand bruikbaar is);
//! 3. op een virtuele Launchpad elke knop van elke pagina indrukken en loslaten;
//! 4. de automatische uitvoering (de originele arrangement-noten) in gesimuleerde tijd afspelen;
//! 5. na Stop controleren of alle lampjes uit zijn.
//!
//! Daarna worden de problemen van alle projecten **per oorzaak** gegroepeerd: één device dat in
//! dertig projecten ontbreekt is één oorzaak, gesorteerd op hoeveel projecten het raakt.
//!
//! Alles is **gesimuleerd** (geen geluidskaart, geen echte Launchpad). Een geslaagde simulatie
//! zegt niets over hoe het op de hardware klinkt of oplicht; dat staat ook zo in het rapport.

use super::importer::{self, Detected};
use super::layout;
use super::limits::Limits;
use super::model::{CONVERTER_VERSION, Compat, Level, Project, Severity, Support, TimelineKind};
use super::runtime::{self, CountingOut, Mode, Rt, SharedCounter, View};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Wat de simulatie heeft gezien.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Simulation {
    /// Knoppen (pagina × noot) die ingedrukt zijn.
    pub buttons_pressed: usize,
    /// Knoppen die bij indrukken niets deden (geen klank, geen licht, geen paginawissel).
    pub silent_buttons: usize,
    pub sounds_started: u64,
    pub light_events: u64,
    /// Lampjes die na Stop nog aan stonden (moet 0 zijn).
    pub leds_after_stop: usize,
    /// Lichtgebeurtenissen op noten zonder plek op de Mini MK3.
    pub led_notes_without_pad: usize,
    /// Automatisch: noten in het arrangement, gestart, en drukken zonder knop op de huidige pagina.
    pub autoplay_notes: usize,
    #[serde(default)]
    pub autoplay_audio_clips: usize,
    pub autoplay_sounds: u64,
    pub autoplay_unbound: u32,
    /// Voorbeelden van drukken zonder knop: "pagina 2, noot 51 (3×)".
    pub autoplay_unbound_examples: Vec<String>,
    /// Drukken op pads die in het origineel bestaan maar leeg zijn (daar ook stil; geen fout).
    #[serde(default)]
    pub autoplay_on_empty_pads: u32,
    pub autoplay_page_changes: usize,
    /// Drukken waarbij een spoor met eigen pagina-automatisering op een andere pagina stond dan
    /// de gedeelde (zie `PageGroup`).
    #[serde(default)]
    pub autoplay_own_page_presses: u32,
    pub samples_loaded: usize,
    pub samples_failed: Vec<String>,
    pub sample_memory_mb: f64,
    pub sample_load_ms: f64,
    /// Er ging iets mis tijdens het afspelen (paniek).
    pub crashed: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DeviceLine {
    pub name: String,
    pub support: String,
    pub count: usize,
    pub note: String,
    /// Waar het device staat (spoor › rack › keten), bij wat niet werkt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ProjectResult {
    /// Bestands- of mapnaam van de bron.
    pub source: String,
    pub title: String,
    pub origin: String,
    pub status: String,
    pub status_code: Option<Compat>,
    pub import_ms: f64,
    pub bpm: f64,
    pub pages: usize,
    pub buttons: usize,
    pub samples: usize,
    pub light_clips: usize,
    pub missing_files: Vec<String>,
    pub areas: Vec<(String, String, String)>,
    pub devices: Vec<DeviceLine>,
    pub warnings: Vec<String>,
    pub simulation: Option<Simulation>,
    /// Import mislukt: de foutmelding.
    pub error: Option<String>,
}

/// Eén gedeelde oorzaak over meerdere projecten.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RootCause {
    /// Stabiele sleutel, bijvoorbeeld `device:Resonator` of `missing-files`.
    pub key: String,
    /// Ernst: `blocker` (project speelt niet), `fidelity` (speelt, maar wijkt af), `info`.
    pub impact: String,
    pub description: String,
    /// Projecten waar dit in voorkomt, met details.
    pub projects: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BatchReport {
    pub generated_unix: u64,
    pub padplay_version: String,
    pub converter_version: u32,
    /// Altijd "simulated": geen geluidskaart en geen echte Launchpad gebruikt.
    pub verification: String,
    pub projects: Vec<ProjectResult>,
    pub root_causes: Vec<RootCause>,
    /// Vergelijking met een eerdere meting (regressies), als die gegeven is.
    pub regressions: Vec<String>,
}

/// Alle projecten in een map: submappen met een Live Set, ZIP's en losse `.als`/`.approj`/… bestanden.
pub fn find_projects(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return vec![root.to_path_buf()];
    }
    if importer::find_als(root).is_some() && std::fs::read_dir(root).map(|r| r.filter_map(|e| e.ok()).any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("als")))).unwrap_or(false) {
        // De map zelf is een project.
        return vec![root.to_path_buf()];
    }
    let mut out: Vec<PathBuf> = std::fs::read_dir(root).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| !matches!(importer::detect(p), Detected::Other)).collect()).unwrap_or_default();
    out.sort();
    out
}

/// Eén project helemaal doorlichten.
pub fn check_project(path: &Path, library: &Path, decode: bool) -> ProjectResult {
    let source = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let mut r = ProjectResult { source: source.clone(), ..Default::default() };
    let (tx, _rx) = crossbeam_channel::unbounded();
    let t0 = Instant::now();
    let cancel = AtomicBool::new(false);
    let outcome = importer::run(path, library, &Limits::default(), &cancel, &tx);
    r.import_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let outcome = match outcome {
        Ok(o) => o,
        Err(e) => {
            r.status = "Import mislukt".into();
            r.error = Some(format!("{e:#}"));
            return r;
        }
    };
    let dir = library.join(&outcome.id);
    let project: Project = match crate::util::load_json(&dir.join("project.json")) {
        Some(p) => p,
        None => {
            r.status = "Import mislukt".into();
            r.error = Some("project.json kon niet gelezen worden".into());
            return r;
        }
    };
    r.title = project.meta.title.clone();
    r.origin = project.meta.source.clone();
    r.status = project.report.status.label().into();
    r.status_code = Some(project.report.status);
    r.bpm = project.bpm;
    r.pages = project.pages.len();
    // Knoppen = pads (pagina, noot) met een actie, ook als een paginagroep er ook een heeft.
    r.buttons = project.all_bindings().map(|b| (b.page, b.note)).collect::<std::collections::HashSet<_>>().len();
    r.samples = project.samples.len();
    r.light_clips = project.lights.len();
    r.missing_files = project.report.missing_files.clone();
    r.areas = project.report.areas.iter().map(|a| (a.name.clone(), a.level.label().to_string(), a.detail.clone())).collect();
    r.devices = project.report.devices.iter().map(|d| DeviceLine { name: d.name.clone(), support: d.support.label().into(), count: d.count, note: d.note.clone(), places: d.places.clone() }).collect();
    r.warnings = project.report.issues.iter().filter(|i| i.severity >= Severity::Warning).map(|i| i.text.clone()).collect();
    let dir2 = dir.clone();
    let sim = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| simulate(&project, &dir2, decode)));
    r.simulation = Some(match sim {
        Ok(s) => s,
        Err(e) => {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "onbekende fout".into());
            Simulation { crashed: Some(msg), ..Default::default() }
        }
    });
    r
}

/// Het project afspelen op een virtuele Launchpad, in gesimuleerde tijd.
pub fn simulate(project: &Project, dir: &Path, decode: bool) -> Simulation {
    let mut sim = Simulation::default();
    let view = Arc::new(Mutex::new(View::default()));
    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let sounds = if decode {
        let s = runtime::load_sounds(project, dir, 48_000, &view, &waker);
        if let Ok(v) = view.lock() {
            sim.samples_loaded = v.samples_loaded;
            sim.samples_failed = v.samples_failed.clone();
            sim.sample_memory_mb = v.memory_mb;
            sim.sample_load_ms = v.load_ms;
        }
        s
    } else {
        // Zonder decoderen: elke klank een korte stille buffer (alleen de logica testen).
        sim.samples_loaded = project.samples.len();
        project.samples.iter().map(|_| Some(runtime::Sound { buf: Arc::new(vec![0.0; 64]), start: 0, end: 32 })).collect()
    };
    sim.led_notes_without_pad = project.lights.iter().flat_map(|c| &c.events).filter(|e| e.color > 0 && layout::note_to_pad(e.note).is_none()).count();
    let counter = Arc::new(CountingOut::default());
    let shared = Arc::new(project.clone());
    let mut rt = Rt::new(shared, sounds, Some(Box::new(SharedCounter(counter.clone()))), None, view, waker);
    let mut now = Instant::now();

    // ---- Elke knop van elke pagina ----
    let mut keys: Vec<(usize, u8)> = project.all_bindings().map(|b| (b.page, b.note)).collect();
    keys.sort();
    keys.dedup();
    for (page, note) in keys {
        rt.jump_page(page);
        let before = (counter.plays.load(Ordering::Relaxed), rt.counters().1, rt.page());
        rt.press(note, 127, now);
        // Licht en vertraagde paginawissels een paar tellen laten lopen.
        let until = now + Duration::from_secs_f64((4.0 * 60.0 / project.bpm.max(20.0)).min(8.0));
        now = run_until(&mut rt, now, until);
        rt.release(note, now);
        now = run_until(&mut rt, now, now + Duration::from_millis(50));
        let after = (counter.plays.load(Ordering::Relaxed), rt.counters().1, rt.page());
        sim.buttons_pressed += 1;
        if after == before {
            sim.silent_buttons += 1;
        }
        // Lang lopende lichten niet laten doorlopen naar de volgende knop.
        rt.stop(now, false);
    }
    sim.sounds_started = counter.plays.load(Ordering::Relaxed);
    sim.light_events = rt.counters().1;
    rt.stop(now, true);
    sim.leds_after_stop = rt.led_state().iter().filter(|c| **c > 0).count();

    // ---- Automatisch: het originele arrangement ----
    if let Some(t) = project.timeline(TimelineKind::Performance).or(project.timeline(TimelineKind::Tutorial)) {
        sim.autoplay_notes = t.notes.len();
        sim.autoplay_audio_clips = t.audio.len();
        sim.autoplay_page_changes = t.page_changes.len() + project.page_groups.iter().map(|g| g.page_changes.len()).sum::<usize>();
        let plays0 = counter.plays.load(Ordering::Relaxed);
        let own0 = rt.own_page_presses();
        rt.start(Mode::Autoplay, now);
        let end = now + Duration::from_secs_f64(t.tempo_map(project.bpm.max(20.0)).seconds_at(t.length_beats() + 8.0).max(0.0) + 3.0);
        now = run_until(&mut rt, now, end.min(now + Duration::from_secs(3600)));
        sim.autoplay_sounds = counter.plays.load(Ordering::Relaxed) - plays0;
        sim.autoplay_own_page_presses = rt.own_page_presses() - own0;
        let mut unbound: Vec<((usize, u8), u32)> = rt.unbound().iter().map(|(k, v)| (*k, *v)).collect();
        unbound.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        // Drukken op een pad die in het origineel leeg is: daar ook stil, dus geen fout.
        let (empty, unbound): (Vec<_>, Vec<_>) = unbound.into_iter().partition(|((p, n), _)| project.empty_pads.iter().any(|e| e.page == *p && e.note == *n));
        sim.autoplay_on_empty_pads = empty.iter().map(|u| u.1).sum();
        sim.autoplay_unbound = unbound.iter().map(|u| u.1).sum();
        sim.autoplay_unbound_examples = unbound.iter().take(8).map(|((p, n), c)| format!("pagina {}, noot {} ({c}×)", p + 1, n)).collect();
        rt.stop(now, true);
        sim.leds_after_stop += rt.led_state().iter().filter(|c| **c > 0).count();
    }
    sim
}

/// De runtime laten lopen in gesimuleerde tijd, van gebeurtenis naar gebeurtenis.
fn run_until(rt: &mut Rt, mut now: Instant, until: Instant) -> Instant {
    let mut guard = 0u32;
    while now < until && guard < 2_000_000 {
        rt.process(now);
        guard += 1;
        if rt.idle() {
            // Ook met een lege wachtrij: nog één stap tot het einde.
            if rt.wake_at(now).is_none() {
                now = until;
                rt.process(now);
                break;
            }
        }
        let next = rt.wake_at(now).unwrap_or(until).max(now + Duration::from_micros(500));
        now = next.min(until);
    }
    rt.process(now);
    now
}

/// De hele verzameling doorlichten.
/// `keep`: bewaar de omgezette projecten in deze map (om ze daarna te bekijken); anders tijdelijk.
pub fn run_batch(paths: &[PathBuf], decode: bool, keep: Option<&Path>, progress: &mut dyn FnMut(usize, usize, &str)) -> BatchReport {
    let lib = keep.map(Path::to_path_buf).unwrap_or_else(|| std::env::temp_dir().join(format!("padplay-compat-{}", std::process::id())));
    let _ = std::fs::create_dir_all(&lib);
    let mut projects = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let name = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        progress(i, paths.len(), &name);
        projects.push(check_project(p, &lib, decode));
    }
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&lib);
    }
    let root_causes = group_causes(&projects);
    BatchReport {
        generated_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        padplay_version: env!("CARGO_PKG_VERSION").into(),
        converter_version: CONVERTER_VERSION,
        verification: "simulated".into(),
        projects,
        root_causes,
        regressions: Vec::new(),
    }
}

/// Cijfers weghalen, zodat dezelfde melding met andere aantallen als één oorzaak telt.
fn normalize(text: &str) -> String {
    let mut out = String::new();
    let mut in_num = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            if !in_num {
                out.push('#');
            }
            in_num = true;
        } else {
            in_num = false;
            out.push(ch);
        }
    }
    out
}

/// Een devicenaam zonder het volgnummer dat Live aan kopieën geeft ("Project Control-1",
/// "MIDI Launcher-12"), zodat dezelfde oorzaak in één groep valt.
fn device_base(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((base, n)) if !base.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => base.trim_end(),
        _ => name,
    }
}

/// Problemen van alle projecten samenvoegen per oorzaak, meest geraakte eerst.
pub fn group_causes(projects: &[ProjectResult]) -> Vec<RootCause> {
    let mut map: BTreeMap<String, RootCause> = BTreeMap::new();
    let mut add = |key: String, impact: &str, desc: String, project: &str, detail: String| {
        let c = map.entry(key.clone()).or_insert_with(|| RootCause { key, impact: impact.into(), description: desc, projects: Vec::new() });
        if impact == "blocker" && c.impact != impact {
            c.impact = impact.into();
        }
        if !c.projects.iter().any(|(p, _)| p == project) {
            c.projects.push((project.to_string(), detail));
        }
    };
    for p in projects {
        let name = if p.title.is_empty() { p.source.as_str() } else { p.title.as_str() };
        if let Some(e) = &p.error {
            let first = e.lines().next().unwrap_or(e);
            add(format!("import:{}", normalize(first)), "blocker", format!("Import mislukt: {}", normalize(first)), name, e.clone());
            continue;
        }
        for d in &p.devices {
            let (impact, what) = match d.support.as_str() {
                s if s == Support::Unknown.label() => (if p.status_code.is_some_and(Compat::can_play) { "fidelity" } else { "blocker" }, "Onbekend device"),
                s if s == Support::Unsupported.label() => ("fidelity", "Device herkend maar niet nagebootst"),
                s if s == Support::Approximated.label() => ("fidelity", "Device benaderd"),
                _ => continue,
            };
            let base = device_base(&d.name);
            let mut detail = format!("{} · {}× · {}", d.name, d.count, d.note);
            if !d.places.is_empty() {
                detail.push_str(&format!(" · waar: {}", d.places.join("; ")));
            }
            add(format!("device:{base}"), impact, format!("{what}: {base}"), name, detail);
        }
        if !p.missing_files.is_empty() {
            add("missing-files".into(), "blocker", "Bestanden uit het project niet gevonden".into(), name, format!("{} bestand(en), bv. {}", p.missing_files.len(), p.missing_files[0]));
        }
        for (area, level, detail) in &p.areas {
            if level == Level::None.label() {
                add(format!("area:{area}:none"), "fidelity", format!("Onderdeel werkt niet: {area}"), name, detail.clone());
            } else if level == Level::Partial.label() {
                add(format!("area:{area}:partial"), "fidelity", format!("Onderdeel werkt deels: {area}"), name, detail.clone());
            }
        }
        for w in &p.warnings {
            add(format!("warning:{}", normalize(w)), "info", normalize(w), name, w.clone());
        }
        if let Some(s) = &p.simulation {
            if let Some(c) = &s.crashed {
                add("sim:crash".into(), "blocker", "Afspelen liep vast (paniek)".into(), name, c.clone());
            }
            if !s.samples_failed.is_empty() {
                add("sim:sample-decode".into(), "blocker", "Samples konden niet gedecodeerd worden".into(), name, format!("{} bestand(en), bv. {}", s.samples_failed.len(), s.samples_failed[0]));
            }
            if s.leds_after_stop > 0 {
                add("sim:leds-after-stop".into(), "blocker", "Lampjes blijven aan na Stop".into(), name, format!("{} lampjes", s.leds_after_stop));
            }
            if s.silent_buttons > 0 {
                add("sim:silent-buttons".into(), "fidelity", "Knoppen die bij indrukken niets doen".into(), name, format!("{} van {} knoppen", s.silent_buttons, s.buttons_pressed));
            }
            if s.autoplay_unbound > 0 {
                add(
                    "sim:autoplay-unbound".into(),
                    "fidelity",
                    "Automatisch drukt noten zonder knop op de huidige pagina (pagina- of notenindeling wijkt af)".into(),
                    name,
                    format!("{} drukken · {}", s.autoplay_unbound, s.autoplay_unbound_examples.join(", ")),
                );
            }
            if s.led_notes_without_pad > 0 {
                add("sim:led-notes-without-pad".into(), "info", "Lichtgebeurtenissen voor knoppen die de Mini MK3 niet heeft".into(), name, format!("{} gebeurtenissen", s.led_notes_without_pad));
            }
        }
    }
    let mut v: Vec<RootCause> = map.into_values().collect();
    let rank = |i: &str| match i {
        "blocker" => 0,
        "fidelity" => 1,
        _ => 2,
    };
    v.sort_by(|a, b| b.projects.len().cmp(&a.projects.len()).then(rank(&a.impact).cmp(&rank(&b.impact))).then(a.key.cmp(&b.key)));
    v
}

/// Vergelijk met een eerdere meting: wat is slechter geworden?
pub fn regressions(old: &BatchReport, new: &BatchReport) -> Vec<String> {
    let mut out = Vec::new();
    for o in &old.projects {
        let Some(n) = new.projects.iter().find(|n| n.source == o.source) else {
            out.push(format!("{}: ontbreekt in de nieuwe meting", o.source));
            continue;
        };
        if let (Some(a), Some(b)) = (o.status_code, n.status_code)
            && b > a
        {
            out.push(format!("{}: status {} → {}", o.source, a.label(), b.label()));
        }
        if o.error.is_none() && n.error.is_some() {
            out.push(format!("{}: import mislukt ({})", o.source, n.error.clone().unwrap_or_default()));
        }
        let lower = |what: &str, a: usize, b: usize, out: &mut Vec<String>| {
            if b < a {
                out.push(format!("{}: {what} {a} → {b}", o.source));
            }
        };
        lower("pagina's", o.pages, n.pages, &mut out);
        lower("knoppen", o.buttons, n.buttons, &mut out);
        lower("klanken", o.samples, n.samples, &mut out);
        lower("lichtclips", o.light_clips, n.light_clips, &mut out);
        if let (Some(a), Some(b)) = (&o.simulation, &n.simulation) {
            lower("gestarte klanken (knoppen)", a.sounds_started as usize, b.sounds_started as usize, &mut out);
            lower("lichtgebeurtenissen (knoppen)", a.light_events as usize, b.light_events as usize, &mut out);
            lower("klanken in Automatisch", a.autoplay_sounds as usize, b.autoplay_sounds as usize, &mut out);
            lower("audioclips op de tijdlijn", a.autoplay_audio_clips, b.autoplay_audio_clips, &mut out);
            for failure in b.samples_failed.iter().filter(|failure| !a.samples_failed.contains(failure)) {
                out.push(format!("{}: nieuwe fout bij laden van audio ({failure})", o.source));
            }
            if b.silent_buttons > a.silent_buttons {
                out.push(format!("{}: stille knoppen {} → {}", o.source, a.silent_buttons, b.silent_buttons));
            }
            if b.autoplay_unbound > a.autoplay_unbound {
                out.push(format!("{}: drukken zonder knop in Automatisch {} → {}", o.source, a.autoplay_unbound, b.autoplay_unbound));
            }
            if b.leds_after_stop > a.leds_after_stop {
                out.push(format!("{}: lampjes na Stop {} → {}", o.source, a.leds_after_stop, b.leds_after_stop));
            }
            if b.crashed.is_some() && a.crashed.is_none() {
                out.push(format!("{}: afspelen loopt nu vast", o.source));
            }
        }
    }
    out
}

/// Leesbaar rapport (Markdown).
pub fn to_markdown(r: &BatchReport) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let _ = writeln!(s, "# PadPlay-compatibiliteitsrapport\n");
    let _ = writeln!(s, "- PadPlay {} · omzetversie {}", r.padplay_version, r.converter_version);
    let _ = writeln!(s, "- Projecten: {}", r.projects.len());
    let _ = writeln!(
        s,
        "- **Verificatie: gesimuleerd.** Import, decoderen van samples en afspelen op een virtuele Launchpad. Geen geluidskaart en geen echte Launchpad gebruikt; dit zegt niets over hoe het klinkt of oplicht op de hardware.\n"
    );
    if !r.regressions.is_empty() {
        let _ = writeln!(s, "## Regressies ten opzichte van de vorige meting\n");
        for x in &r.regressions {
            let _ = writeln!(s, "- {x}");
        }
        s.push('\n');
    }
    let _ = writeln!(s, "## Overzicht\n");
    let _ = writeln!(s, "| Project | Status | Pagina's | Knoppen | Klanken | Licht | Stil | Auto: noten / zonder knop | Lampjes na Stop | Import |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    for p in &r.projects {
        let name = if p.title.is_empty() { &p.source } else { &p.title };
        match &p.simulation {
            Some(m) => {
                let _ = writeln!(
                    s,
                    "| {name} | {} | {} | {} | {} | {} | {} | {} / {} | {} | {:.1} s |",
                    p.status,
                    p.pages,
                    p.buttons,
                    p.samples,
                    p.light_clips,
                    m.silent_buttons,
                    m.autoplay_notes,
                    m.autoplay_unbound,
                    m.leds_after_stop,
                    p.import_ms / 1000.0
                );
            }
            None => {
                let _ = writeln!(s, "| {name} | {} | – | – | – | – | – | – | – | {:.1} s |", p.status, p.import_ms / 1000.0);
            }
        }
    }
    let _ = writeln!(s, "\n## Oorzaken, meest geraakte eerst\n");
    let _ = writeln!(s, "`blocker` = project speelt niet of mist iets wezenlijks · `fidelity` = speelt, maar wijkt af van het origineel · `info` = ter informatie.\n");
    for c in &r.root_causes {
        let _ = writeln!(s, "### {} — {} project(en) · {}\n", c.description, c.projects.len(), c.impact);
        let _ = writeln!(s, "Sleutel: `{}`\n", c.key);
        for (p, d) in &c.projects {
            let _ = writeln!(s, "- **{p}**: {d}");
        }
        s.push('\n');
    }
    let _ = writeln!(s, "## Per project\n");
    for p in &r.projects {
        let name = if p.title.is_empty() { &p.source } else { &p.title };
        let _ = writeln!(s, "### {name}\n");
        let _ = writeln!(s, "- Bron: `{}` · {}", p.source, p.origin);
        let _ = writeln!(s, "- Status: **{}**", p.status);
        if let Some(e) = &p.error {
            let _ = writeln!(s, "- Fout: {e}\n");
            continue;
        }
        let _ = writeln!(s, "- {:.0} BPM · {} pagina's · {} knoppen · {} klanken · {} lichtclips", p.bpm, p.pages, p.buttons, p.samples, p.light_clips);
        for (a, l, d) in &p.areas {
            let _ = writeln!(s, "- {a}: {l}{}", if d.is_empty() { String::new() } else { format!(" — {d}") });
        }
        if let Some(m) = &p.simulation {
            let _ = writeln!(
                s,
                "- Simulatie: {} knoppen ingedrukt, {} stil · {} klanken, {} lichtgebeurtenissen · samples {} geladen, {} mislukt ({:.0} MB, {:.0} ms)",
                m.buttons_pressed,
                m.silent_buttons,
                m.sounds_started,
                m.light_events,
                m.samples_loaded,
                m.samples_failed.len(),
                m.sample_memory_mb,
                m.sample_load_ms
            );
            let _ = writeln!(
                s,
                "- Automatisch: {} noten en {} audioclips op de tijdlijn, {} klanken gestart, {} drukken zonder knop, {} paginawissels",
                m.autoplay_notes, m.autoplay_audio_clips, m.autoplay_sounds, m.autoplay_unbound, m.autoplay_page_changes
            );
            if !m.autoplay_unbound_examples.is_empty() {
                let _ = writeln!(s, "  - Zonder knop: {}", m.autoplay_unbound_examples.join(", "));
            }
            if m.autoplay_on_empty_pads > 0 {
                let _ = writeln!(s, "  - {} druk(ken) op pads die in het origineel leeg zijn (daar ook stil)", m.autoplay_on_empty_pads);
            }
            if m.autoplay_own_page_presses > 0 {
                let _ = writeln!(s, "  - {} druk(ken) terwijl een lichtspoor volgens zijn eigen automatisering op een andere pagina stond", m.autoplay_own_page_presses);
            }
            if let Some(c) = &m.crashed {
                let _ = writeln!(s, "- **Vastgelopen:** {c}");
            }
        }
        if !p.devices.is_empty() {
            let _ = writeln!(s, "\n| Device | Ondersteuning | Aantal | Toelichting |\n|---|---|---|---|");
            for d in &p.devices {
                let mut note = d.note.replace('|', "/");
                if !d.places.is_empty() {
                    note.push_str(&format!("<br>waar: {}", d.places.join("; ").replace('|', "/")));
                }
                let _ = writeln!(s, "| {} | {} | {} | {} |", d.name, d.support, d.count, note);
            }
        }
        if !p.missing_files.is_empty() {
            let _ = writeln!(s, "\nOntbrekende bestanden:");
            for f in p.missing_files.iter().take(30) {
                let _ = writeln!(s, "- `{f}`");
            }
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(name: &str, devices: &[(&str, Support)]) -> ProjectResult {
        ProjectResult {
            source: name.into(),
            title: name.into(),
            status_code: Some(Compat::Playable),
            devices: devices.iter().map(|(n, s)| DeviceLine { name: n.to_string(), support: s.label().into(), count: 1, note: String::new(), places: Vec::new() }).collect(),
            simulation: Some(Simulation::default()),
            ..Default::default()
        }
    }

    #[test]
    fn shared_device_is_one_cause_ranked_first() {
        let mut ps = vec![
            result("A", &[("Resonator", Support::Unsupported), ("EQ Eight", Support::Unsupported)]),
            result("B", &[("Resonator", Support::Unsupported)]),
            result("C", &[("Resonator", Support::Unsupported), ("Mystery", Support::Unknown)]),
        ];
        let c = group_causes(&ps);
        assert_eq!(c[0].key, "device:Resonator");
        assert_eq!(c[0].projects.len(), 3);
        assert!(c.iter().any(|x| x.key == "device:Mystery" && x.impact == "fidelity"));
        let mut blocked = result("D", &[("Mystery", Support::Unknown)]);
        blocked.status_code = Some(Compat::UnsupportedProject);
        ps.push(blocked);
        assert!(group_causes(&ps).iter().any(|x| x.key == "device:Mystery" && x.impact == "blocker"));
    }

    #[test]
    fn device_copies_share_one_cause() {
        let ps = vec![result("A", &[("Project Control-1", Support::Unsupported)]), result("B", &[("Project Control", Support::Unsupported)])];
        let c = group_causes(&ps);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].projects.len(), 2);
        assert_eq!(device_base("Resonator v3.0"), "Resonator v3.0");
        assert_eq!(device_base("-1"), "-1");
    }

    #[test]
    fn warnings_with_different_numbers_group_together() {
        let mut a = result("A", &[]);
        a.warnings = vec!["12 lichtgebeurtenissen zonder plek".into()];
        let mut b = result("B", &[]);
        b.warnings = vec!["6188 lichtgebeurtenissen zonder plek".into()];
        let c = group_causes(&[a, b]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].projects.len(), 2);
    }

    #[test]
    fn regressions_are_detected() {
        let mut old = BatchReport::default();
        let mut p = result("A", &[]);
        p.pages = 6;
        p.simulation = Some(Simulation { sounds_started: 300, ..Default::default() });
        old.projects.push(p.clone());
        let mut new = old.clone();
        assert!(regressions(&old, &new).is_empty());
        new.projects[0].pages = 5;
        new.projects[0].status_code = Some(Compat::UnsupportedDevices);
        let simulation = new.projects[0].simulation.as_mut().unwrap();
        simulation.sounds_started = 10;
        simulation.samples_failed.push("test.wav".into());
        let r = regressions(&old, &new);
        assert_eq!(r.len(), 4, "{r:?}");
        assert!(r.iter().any(|message| message.contains("test.wav")));
    }

    /// Een klein project door de hele simulatie: knoppen, automatisch, en alles uit na Stop.
    #[test]
    fn simulation_on_a_small_project() {
        use super::super::model::*;
        let p = Project {
            format_version: FORMAT_VERSION,
            id: "t".into(),
            bpm: 120.0,
            pages: vec![Page { name: "1".into() }, Page { name: "2".into() }],
            page_buttons: vec![PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }],
            samples: vec![Sample {
                file: "assets/a.wav".into(),
                start: 0,
                end: 10,
                source_rate: 1000,
                gain: 1.0,
                pan: 0.0,
                transpose: 0.0,
                vel_to_vol: 0.0,
                fade_in_ms: 0.0,
                fade_out_ms: 0.0,
                gate: false,
                looped: false,
                eq: Vec::new(),
                reverb: Vec::new(),
                fx: Vec::new(),
                render: None,
            }],
            lights: vec![LightClip {
                name: "l".into(),
                ticks_per_beat: 96,
                skip_silence: false,
                depth: None,
                repeat_ticks: None,
                choke_group: None,
                events: vec![LightEvent { tick: 0, note: 36, color: 5, rgb: None, ..Default::default() }, LightEvent { tick: 1000, note: 37, color: 9, rgb: None, ..Default::default() }],
                ..LightClip::default()
            }],
            bindings: vec![
                Binding { page: 0, note: 36, choke: 0, press: vec![Action::PlaySample { sample: 0 }, Action::StartLight { clip: 0 }], release: vec![] },
                Binding { page: 0, note: 37, choke: 0, press: vec![], release: vec![] },
                Binding { page: 1, note: 36, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] },
            ],
            timelines: vec![Timeline {
                name: "t".into(),
                kind: TimelineKind::Performance,
                origin: Origin::Original,
                start_page: 0,
                notes: vec![TimelineNote { beat: 0.0, len: 0.5, note: 36, velocity: 100 }, TimelineNote { beat: 1.0, len: 0.5, note: 51, velocity: 100 }],
                audio: Vec::new(),
                guide_color: None,
                page_changes: vec![],
                tempo: vec![],
            }],
            ..Default::default()
        };
        let s = simulate(&p, Path::new("."), false);
        assert_eq!(s.buttons_pressed, 3);
        assert_eq!(s.silent_buttons, 1, "pad 37 doet niets");
        assert!(s.light_events >= 1);
        assert_eq!(s.leds_after_stop, 0);
        assert_eq!(s.autoplay_notes, 2);
        assert_eq!(s.autoplay_sounds, 1);
        assert_eq!(s.autoplay_unbound, 1, "noot 51 heeft geen knop");
        assert_eq!(s.autoplay_on_empty_pads, 0);
        assert!(s.crashed.is_none());
        // Regressie (Senorita, xenogenesis): is pad 51 in het origineel een lege pad, dan is de
        // stille druk trouw aan het origineel en geen indelingsfout.
        let mut p = p;
        p.empty_pads.push(PadRef { page: 0, note: 51 });
        let s = simulate(&p, Path::new("."), false);
        assert_eq!(s.autoplay_unbound, 0);
        assert_eq!(s.autoplay_on_empty_pads, 1);
    }
}
