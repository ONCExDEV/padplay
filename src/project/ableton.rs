//! Een Ableton Live Set (`.als`) omzetten naar het eigen projectmodel.
//!
//! Herkent de opbouw die Launchpad-projecten gebruiken (zoals Kaskobi's MIDI Manager-sjabloon):
//! - een audiospoor met een Instrument Rack waarvan elke keten één pagina is (keuze via de
//!   ketenkiezer), met per pagina een Drum Rack: één pad = één noot = één Simpler;
//! - een lichtspoor met een MIDI Effect Rack met dezelfde pagina-indeling, waarin
//!   MIDI Launchers per noot een lichtbestand (.mid) afspelen;
//! - een tutorialspoor en het audiospoor met een arrangement-clip (wat er gedrukt wordt).
//!
//! Een project met één Drum Rack zonder pagina's werkt ook (één pagina).
//! Wat niet herkend of niet nagebootst wordt, komt in het compatibiliteitsrapport.

use super::archive::{rel_path, resolve_inside};
use super::kaskobi::{self, Kind};
use super::layout::note_to_pad;
use super::limits::Limits;
use super::midifile::{self, MidiFile};
use super::model::*;
use super::resonator;
use super::xml::{Doc, Node};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Een bestand dat het project nodig heeft (wordt naar de projectmap gekopieerd).
#[derive(Clone, Debug)]
pub struct Asset {
    pub source: PathBuf,
    /// Pad binnen de projectmap (`assets/…`).
    pub dest: String,
}

pub struct Converted {
    pub project: Project,
    pub assets: Vec<Asset>,
}

/// Zoekt bestanden waarnaar het project verwijst, alleen binnen de projectmap.
/// Onthoudt elke opzoeking met haar uitkomst, voor de vingerafdruk van de importcache.
pub struct Resolver {
    base: PathBuf,
    by_name: HashMap<String, Vec<PathBuf>>,
    lookups: std::cell::RefCell<std::collections::BTreeMap<String, Lookup>>,
}

/// Uitkomst van één opzoeking: het gekozen bestand en, bij een keuze op bestandsnaam tussen
/// meerdere bestanden, alle kandidaten (dubbelzinnig).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    pub found: Option<PathBuf>,
    pub candidates: Vec<PathBuf>,
}

impl Resolver {
    pub fn new(base: &Path) -> Self {
        let mut by_name: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for e in walkdir::WalkDir::new(base).max_depth(10).follow_links(false).into_iter().filter_map(|e| e.ok()).take(100_000) {
            if !e.file_type().is_file() {
                continue;
            }
            let p = e.path();
            if p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("__MACOSX")) {
                continue;
            }
            if let Some(n) = p.file_name() {
                by_name.entry(n.to_string_lossy().to_lowercase()).or_default().push(p.to_path_buf());
            }
        }
        Self { base: base.to_path_buf(), by_name, lookups: Default::default() }
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Alle opzoekingen tot nu toe, gesorteerd op verwijzing (`relatief|absoluut`).
    pub fn lookups(&self) -> Vec<(String, Lookup)> {
        self.lookups.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// Eerst het relatieve pad uit het project; anders op bestandsnaam (projecten die van een
    /// andere computer komen hebben absolute paden die hier niet bestaan).
    pub fn resolve(&self, rel: Option<&str>, abs: Option<&str>) -> Option<PathBuf> {
        let lookup = self.find(rel, abs);
        let found = lookup.found.clone();
        self.lookups.borrow_mut().insert(format!("{}|{}", rel.unwrap_or(""), abs.unwrap_or("")), lookup);
        found
    }

    fn find(&self, rel: Option<&str>, abs: Option<&str>) -> Lookup {
        let none = Lookup { found: None, candidates: Vec::new() };
        if let Some(r) = rel.filter(|r| !r.is_empty())
            && let Some(p) = resolve_inside(&self.base, r)
            && p.is_file()
        {
            return Lookup { found: Some(p), candidates: Vec::new() };
        }
        let Some(want) = rel.filter(|r| !r.is_empty()).or(abs) else { return none };
        let Some(name) = want.rsplit(['/', '\\']).next().map(str::to_lowercase) else { return none };
        let Some(found) = self.by_name.get(&name) else { return none };
        if found.len() == 1 {
            return Lookup { found: Some(found[0].clone()), candidates: Vec::new() };
        }
        // Meerdere met dezelfde naam: die waarvan de map het best overeenkomt.
        let parts: Vec<String> = want.split(['/', '\\']).map(|s| s.to_lowercase()).collect();
        let best = found
            .iter()
            .max_by_key(|p| {
                let comps: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
                comps.iter().rev().zip(parts.iter().rev()).take_while(|(a, b)| a == b).count()
            })
            .cloned();
        Lookup { found: best, candidates: found.clone() }
    }
}

/// Ableton's Pitch-device dat niets verandert: toonhoogte 0 en het hele bereik 0–127 door.
fn pitcher_passes_through(d: Node<'_>) -> bool {
    d.val_f64("Pitch/Manual").unwrap_or(0.0) == 0.0 && d.val_f64("Lowest/Manual").unwrap_or(0.0) <= 0.0 && d.val_f64("Range/Manual").unwrap_or(127.0) >= 127.0
}

/// Een Ableton Velocity-effect dat elke noot dezelfde aanslag geeft, of `None`.
///
/// - Mode 2 (Fixed): altijd Out Hi.
/// - Mode 0 (Clip) met Out Low == Out Hi: elke noot (ook buiten het bereik, die wordt geknipt)
///   komt op die ene waarde uit.
///
/// Random moet 0 zijn; anders varieert de uitkomst. Gate (Mode 1) laat noten weg en telt niet.
fn velocity_fixed(d: Node<'_>) -> Option<u8> {
    if !is_on(d) || d.val_f64("Random/Manual").unwrap_or(0.0) != 0.0 {
        return None;
    }
    let hi = d.val_f64("MaxOut/Manual")?;
    let lo = d.val_f64("MinOut/Manual")?;
    let v = match d.val_f64("Mode/Manual").unwrap_or(0.0) as i32 {
        2 => hi,
        0 if lo == hi => hi,
        _ => return None,
    };
    (1.0..=127.0).contains(&v).then_some(v as u8)
}

/// Een bestandsverwijzing uit een Live Set: (relatief pad, absoluut pad).
///
/// Twee vormen:
/// - Live 11/12: `<RelativePath Value="Lights/a1.mid"/>` en `<Path Value="C:/…/a1.mid"/>`.
/// - Live 10 (en ouder): `<RelativePath>` met per map een `<RelativePathElement Dir="Lights"/>`
///   en de bestandsnaam los in `<Name Value="a1.mid"/>`; een lege `Dir` is de bovenliggende map.
///   Een absoluut pad staat daar alleen als Mac-alias in `Data`; dat wordt niet gebruikt.
///
/// `node` mag de `FileRef` zelf zijn of iets erboven (lichtbestanden hebben een geneste
/// `FileRef/FileRef`); gebruikt wordt de eerste `FileRef` met een `RelativePath`, `Path` of `Name`.
pub fn file_ref(node: Node<'_>) -> (Option<String>, Option<String>) {
    let is_ref = |n: &Node<'_>| n.tag() == "FileRef" && (n.child("RelativePath").is_some() || n.child("Path").is_some() || n.child("Name").is_some());
    let Some(fref) = std::iter::once(node).chain(node.subtree()).find(is_ref) else { return (None, None) };
    let abs = fref.val("Path").map(str::to_string);
    let rp = fref.child("RelativePath");
    if let Some(v) = rp.and_then(|r| r.value()) {
        return (Some(v.to_string()), abs);
    }
    let name = fref.val("Name").filter(|n| !n.is_empty());
    let Some(name) = name else { return (None, abs) };
    let mut parts: Vec<&str> = rp.map(|r| r.children().filter(|c| c.tag() == "RelativePathElement").map(|c| c.attr("Dir").filter(|d| !d.is_empty()).unwrap_or("..")).collect()).unwrap_or_default();
    parts.push(name);
    (Some(parts.join("/")), abs)
}

/// Nette naam van een device (Max-devices: naam van de patch).
pub fn device_name(d: Node<'_>) -> String {
    if d.tag().starts_with("MxDevice") {
        let (rel, abs) = d.child("PatchSlot").map(file_ref).unwrap_or_default();
        let path = rel.filter(|s| !s.is_empty()).or(abs);
        let name = path.as_deref().and_then(|p| p.rsplit(['/', '\\']).next()).unwrap_or("Max-device");
        return name.trim_end_matches(".amxd").to_string();
    }
    match d.tag() {
        "OriginalSimpler" => "Simpler",
        "MultiSampler" => "Sampler",
        "DrumGroupDevice" => "Drum Rack",
        "InstrumentGroupDevice" => "Instrument Rack",
        "MidiEffectGroupDevice" => "MIDI Effect Rack",
        "AudioEffectGroupDevice" => "Audio Effect Rack",
        "StereoGain" => "Utility",
        "Eq8" => "EQ Eight",
        t => t,
    }
    .to_string()
}

fn is_on(d: Node<'_>) -> bool {
    d.val_bool("On/Manual").unwrap_or(true)
}

/// Utility die alleen het volume (en eventueel dempen) verandert: breedte 1, balans 0, geen mono
/// of fase-omkering, beide kanalen. Dan is de nabootsing (lineaire versterking) exact.
fn utility_is_plain(d: Node<'_>) -> bool {
    let f = |p: &str, want: f64| d.val_f64(p).is_none_or(|v| (v - want).abs() < 1e-4);
    let off = |p: &str| d.val_bool(p) != Some(true);
    f("Balance/Manual", 0.0)
        && f("StereoWidth/Manual", 1.0)
        && f("MidSideBalance/Manual", 1.0)
        && d.val_i64("ChannelMode/Manual").is_none_or(|m| m == 1)
        && off("Mono/Manual")
        && off("BassMono/Manual")
        && off("PhaseInvertL/Manual")
        && off("PhaseInvertR/Manual")
}

/// EQ Eight lezen: de aan-staande banden (parameterset A). `None` als het geen stereo-EQ is
/// (L/R of M/S gebruikt aparte instellingen per kant; dat wordt niet nagebootst).
fn eq_device(d: Node<'_>) -> Option<EqDevice> {
    if d.val_i64("Mode_global").or_else(|| d.val_i64("Mode_global/Manual")).unwrap_or(0) != 0 {
        return None;
    }
    let mut bands = Vec::new();
    for i in 0..8 {
        let p = |k: &str| format!("Bands.{i}/ParameterA/{k}/Manual");
        if d.val_bool(&p("IsOn")) != Some(true) {
            continue;
        }
        bands.push(EqBand {
            mode: d.val_i64(&p("Mode")).unwrap_or(3).clamp(0, 7) as u8,
            freq: d.val_f64(&p("Freq")).unwrap_or(1000.0) as f32,
            gain_db: d.val_f64(&p("Gain")).unwrap_or(0.0) as f32,
            q: d.val_f64(&p("Q")).unwrap_or(std::f64::consts::FRAC_1_SQRT_2) as f32,
        });
    }
    Some(EqDevice { bands, scale: d.val_f64("Scale/Manual").unwrap_or(1.0).clamp(-2.0, 2.0) as f32, out_db: d.val_f64("GlobalGain/Manual").unwrap_or(0.0).clamp(-12.0, 12.0) as f32 })
}

/// Een Limiter-device: (versterking lineair, instellingen).
fn limiter(d: Node<'_>) -> (f32, LimiterParams) {
    let gain = 10f32.powf(d.val_f64("Gain/Manual").unwrap_or(0.0).clamp(-24.0, 24.0) as f32 / 20.0);
    // Vooruitkijken: keuzelijst 1,5 / 3 / 6 ms.
    let lookahead_ms = match d.val_i64("Lookahead/Manual").unwrap_or(1) {
        0 => 1.5,
        2 => 6.0,
        _ => 3.0,
    };
    let p = LimiterParams {
        ceiling_db: d.val_f64("Ceiling/Manual").unwrap_or(-0.3).clamp(-60.0, 0.0) as f32,
        release_ms: d.val_f64("Release/Manual").unwrap_or(300.0).clamp(1.0, 3000.0) as f32,
        lookahead_ms,
        auto_release: d.val_bool("AutoRelease/Manual").unwrap_or(false),
    };
    (gain, p)
}

/// De keten na het optellen: devices (Limiter, Utility) en fader van het audiospoor, dan van de
/// groepen waar het in zit, dan van de master. Lineaire versterking tussen twee Limiters wordt
/// samengevoegd in de stap van de volgende Limiter.
fn bus_chain(chain: &[Node<'_>]) -> (Vec<BusStage>, usize) {
    let mut stages = Vec::new();
    let mut pending = 1.0f32;
    let mut limiters = 0;
    for t in chain {
        if let Some(devs) = track_devices(*t).or_else(|| t.path("DeviceChain/Devices")) {
            for d in devs.children().filter(|d| is_on(*d)) {
                match d.tag() {
                    "Limiter" => {
                        let (g, p) = limiter(d);
                        stages.push(BusStage { gain: pending * g, limiter: Some(p) });
                        pending = 1.0;
                        limiters += 1;
                    }
                    "StereoGain" => {
                        pending *= if d.val_bool("Mute/Manual") == Some(true) { 0.0 } else { d.val_f64("Gain/Manual").unwrap_or(1.0).clamp(0.0, 8.0) as f32 };
                    }
                    _ => {}
                }
            }
        }
        pending *= t.val_f64("DeviceChain/Mixer/Volume/Manual").unwrap_or(1.0).clamp(0.0, 4.0) as f32;
    }
    if (pending - 1.0).abs() > 1e-6 || stages.is_empty() {
        stages.push(BusStage { gain: pending, limiter: None });
    }
    (stages, limiters)
}

/// De devices van een rack-keten.
fn branch_devices<'a>(branch: Node<'a>) -> Option<Node<'a>> {
    branch.child("DeviceChain")?.children().find_map(|c| c.child("Devices"))
}

fn track_devices<'a>(track: Node<'a>) -> Option<Node<'a>> {
    track.path("DeviceChain/DeviceChain/Devices")
}

fn branches<'a>(rack: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    rack.child("Branches").into_iter().flat_map(|b| b.children())
}

/// Ketenkiezer-bereik van een keten (pagina-index als Min == Max).
fn selector(branch: Node<'_>) -> Option<(i64, i64)> {
    Some((branch.val_i64("BranchSelectorRange/Min")?, branch.val_i64("BranchSelectorRange/Max")?))
}

fn key_range(branch: Node<'_>) -> (u8, u8) {
    let lo = branch.val_i64("ZoneSettings/KeyRange/Min").unwrap_or(0).clamp(0, 127) as u8;
    let hi = branch.val_i64("ZoneSettings/KeyRange/Max").unwrap_or(127).clamp(0, 127) as u8;
    (lo, hi.max(lo))
}

fn branch_volume(branch: Node<'_>) -> f32 {
    branch.val_f64("MixerDevice/Volume/Manual").unwrap_or(1.0).clamp(0.0, 4.0) as f32
}

fn branch_audible(branch: Node<'_>) -> bool {
    branch.val_bool("MixerDevice/Speaker/Manual").unwrap_or(true)
}

fn name_of(n: Node<'_>) -> String {
    n.val("Name/EffectiveName").or_else(|| n.val("Name/UserName")).or_else(|| n.val("Name")).unwrap_or("").to_string()
}

/// Alle devices in een keten, ook binnen racks (voor het rapport).
fn walk(devices: Node<'_>, f: &mut dyn FnMut(Node<'_>)) {
    for d in devices.children() {
        f(d);
        for b in branches(d) {
            if let Some(inner) = branch_devices(b) {
                walk(inner, f);
            }
        }
    }
}

/// Pagina-rack: ketens met een vaste kiezerwaarde 0..max. Geeft (pagina, keten).
fn page_branches<'a>(rack: Node<'a>, max_pages: usize) -> Vec<(usize, Node<'a>)> {
    let mut out = Vec::new();
    for b in branches(rack) {
        if let Some((lo, hi)) = selector(b)
            && lo == hi
            && (0..max_pages as i64).contains(&lo)
        {
            out.push((lo as usize, b));
        }
    }
    out
}

/// Noten `lo..=hi` als bitmasker (bit n = noot n).
fn range_mask((lo, hi): (u8, u8)) -> u128 {
    let hi = hi.min(127);
    if lo > hi {
        return 0;
    }
    let upto = |n: u8| if n >= 127 { u128::MAX } else { (1u128 << (n + 1)) - 1 };
    upto(hi) & !(if lo == 0 { 0 } else { upto(lo - 1) })
}

/// Een MIDI-rack dat alleen uit doorlatende Pitch-devices bestaat: welke noten hij doorlaat
/// (de toetsbereiken van zijn hoorbare ketens samen). Anders `None`.
fn note_filter(rack: Node<'_>) -> Option<u128> {
    let mut pass = 0u128;
    let mut any = false;
    for b in branches(rack) {
        let devs = branch_devices(b)?;
        let mut list = devs.children().filter(|d| is_on(*d)).peekable();
        list.peek()?;
        if !list.all(|d| d.tag() == "MidiPitcher" && pitcher_passes_through(d)) {
            return None;
        }
        any = true;
        if branch_audible(b) {
            pass |= range_mask(key_range(b));
        }
    }
    any.then_some(pass)
}

fn contains_tag(devices: Node<'_>, tag: &str) -> bool {
    devices.children().any(|d| d.tag() == tag)
}

struct Builder<'r> {
    limits: &'r Limits,
    resolver: &'r Resolver,
    project: Project,
    assets: HashMap<PathBuf, String>,
    sample_keys: HashMap<String, usize>,
    light_files: HashMap<PathBuf, Option<usize>>,
    bindings: HashMap<(usize, u8), Binding>,
    missing: Vec<String>,
    lights_unplaced_notes: usize,
    lights_other_channels: usize,
    /// MIDIext-lichten met een "Shift" ≠ 0 of andere afwijkende instellingen (niet toegepast).
    midiext_shifted: usize,
    midiext_other: usize,
    /// Gegenereerde Resonator-clips per (vorm, noot) en het aantal pads dat er een start.
    resonator_clips: HashMap<(resonator::Shape, u8), usize>,
    resonator_pads: usize,
    /// Kopieën van lichtclips in een Depths-laag: (bronclip, laag) → kopie.
    layered: HashMap<(usize, Depth), usize>,
    flags: Flags,
    /// EQ Eight-devices in de ketens rond de klank die nu gelezen wordt (buiten naar binnen).
    eq_stack: Vec<EqDevice>,
    /// Automatiseringslijnen van het audiospoor: doel-id → (beginwaarde, punten).
    envelopes: HashMap<String, Envelope>,
    /// Doel-id → index in `project.automations` (lijnen die een `Select` volgt).
    selected_automations: HashMap<String, usize>,
    /// Pads met een geautomatiseerde ketenkiezer (`Select`), en racks waar dat niet lukte.
    select_pads: usize,
    select_failed: usize,
    /// Automatiseringslijnen op ketenkiezers die een Multi Effect zelf bedient.
    cycled_automations: std::collections::BTreeSet<String>,
}

#[derive(Default)]
struct Flags {
    page_switcher_pages: Option<usize>,
    resonator: bool,
    iris: bool,
    depths: bool,
    eq: bool,
    /// EQ Eight in L/R- of M/S-stand (niet nagebootst).
    eq_other: bool,
    /// Utility die meer doet dan het volume (breedte, balans, mono …).
    utility_extra: bool,
    limiter: bool,
    /// Limiters in de keten na het optellen (nagebootst).
    bus_limiters: usize,
    warped: bool,
    transposed: bool,
    sliced: bool,
    multisample: bool,
    guide_velocity: Option<u8>,
}

impl Builder<'_> {
    fn binding(&mut self, page: usize, note: u8) -> &mut Binding {
        self.bindings.entry((page, note)).or_insert_with(|| Binding { page, note, choke: 0, press: Vec::new(), release: Vec::new() })
    }

    fn asset(&mut self, src: &Path) -> String {
        if let Some(d) = self.assets.get(src) {
            return d.clone();
        }
        let rel = rel_path(self.resolver.base(), src).unwrap_or_else(|| src.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| "bestand".into()));
        let clean: Vec<String> = rel.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").map(crate::ui::safe_file_name).collect();
        let mut dest = format!("assets/{}", clean.join("/"));
        // Twee bronnen die op dezelfde naam uitkomen: nummeren.
        let mut k = 1;
        while self.assets.values().any(|v| v.eq_ignore_ascii_case(&dest)) {
            k += 1;
            dest = format!("assets/{k}/{}", clean.join("/"));
        }
        self.assets.insert(src.to_path_buf(), dest.clone());
        dest
    }

    fn add_sample(&mut self, s: Sample) -> usize {
        let key = format!("{s:?}");
        if let Some(&i) = self.sample_keys.get(&key) {
            return i;
        }
        self.project.samples.push(s);
        let i = self.project.samples.len() - 1;
        self.sample_keys.insert(key, i);
        i
    }

    fn missing(&mut self, what: &str) {
        if !self.missing.iter().any(|m| m == what) {
            self.missing.push(what.to_string());
        }
    }

    /// Een Simpler omzetten naar een klank.
    fn simpler(&mut self, d: Node<'_>, extra_gain: f32) -> Option<usize> {
        let parts = d.path("Player/MultiSampleMap/SampleParts")?;
        let mut it = parts.children().filter(|c| c.tag() == "MultiSamplePart");
        let part = it.next()?;
        if it.next().is_some() {
            self.flags.multisample = true;
        }
        let (rel, abs) = file_ref(part.path("SampleRef/FileRef")?);
        let (rel, abs) = (rel.as_deref(), abs.as_deref());
        let Some(src) = self.resolver.resolve(rel, abs) else {
            let shown = rel.filter(|r| !r.is_empty()).or(abs).unwrap_or("?");
            self.missing(shown);
            return None;
        };
        let rate = part.val_i64("SampleRef/DefaultSampleRate").unwrap_or(44_100).clamp(4_000, 768_000) as u32;
        let duration = part.val_i64("SampleRef/DefaultDuration").filter(|&d| d > 0);
        let start = part.val_i64("SampleStart").unwrap_or(0).max(0) as u64;
        let mut end = part.val_i64("SampleEnd").map(|e| e.max(0) as u64 + 1).or(duration.map(|d| d as u64)).unwrap_or(u64::MAX);
        if let Some(d) = duration {
            end = end.min(d as u64);
        }
        if end <= start {
            return None;
        }
        let vol_db = d.val_f64("VolumeAndPan/Volume/Manual").unwrap_or(0.0).clamp(-70.0, 24.0);
        let part_vol = part.val_f64("Volume").unwrap_or(1.0).clamp(0.0, 4.0);
        let gain = (10f64.powf(vol_db / 20.0) * part_vol) as f32 * extra_gain;
        let pan = (d.val_f64("VolumeAndPan/Panorama/Manual").unwrap_or(0.0) + part.val_f64("Panorama").unwrap_or(0.0)).clamp(-1.0, 1.0) as f32;
        let transpose = (d.val_f64("Pitch/TransposeKey/Manual").unwrap_or(0.0) + d.val_f64("Pitch/TransposeFine/Manual").unwrap_or(0.0) / 100.0) as f32;
        if transpose.abs() > 0.01 {
            self.flags.transposed = true;
        }
        if part.val_bool("SampleWarpProperties/IsWarped") == Some(true) {
            self.flags.warped = true;
        }
        let mode = d.val_i64("Globals/PlaybackMode").unwrap_or(1);
        if mode == 2 {
            self.flags.sliced = true;
        }
        let (gate, fade_in, fade_out) = if mode == 1 || mode == 2 {
            let sustain = d.val_i64("VolumeAndPan/OneShotEnvelope/SustainMode/Manual").unwrap_or(0);
            (sustain == 1, d.val_f64("VolumeAndPan/OneShotEnvelope/FadeInTime/Manual").unwrap_or(0.1), d.val_f64("VolumeAndPan/OneShotEnvelope/FadeOutTime/Manual").unwrap_or(0.1))
        } else {
            // Klassiek: speelt zolang de toets ingedrukt is, daarna de release van de envelop.
            (true, d.val_f64("VolumeAndPan/Envelope/AttackTime/Manual").unwrap_or(0.1), d.val_f64("VolumeAndPan/Envelope/ReleaseTime/Manual").unwrap_or(50.0))
        };
        let file = self.asset(&src);
        let s = Sample {
            file,
            start,
            end,
            source_rate: rate,
            gain,
            pan,
            transpose,
            vel_to_vol: d.val_f64("VolumeAndPan/VolumeVelScale/Manual").unwrap_or(0.0).clamp(0.0, 1.0) as f32,
            fade_in_ms: fade_in.clamp(0.0, 10_000.0) as f32,
            fade_out_ms: fade_out.clamp(0.0, 60_000.0) as f32,
            gate,
            looped: false,
            eq: self.eq_stack.clone(),
        };
        Some(self.add_sample(s))
    }

    /// De keten van één pad: Simplers, Auto-Page en geneste Instrument Racks (lagen).
    /// Een geneste keten klinkt mee als de noot en volle aanslag in haar zone vallen en de
    /// ketenkiezer van dat rack in haar bereik staat (zoals Ableton dat doet).
    fn pad_chain(&mut self, devs: Node<'_>, gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) {
        if depth > 8 {
            return;
        }
        // Utility in de keten: volume (lineaire versterking; breedte e.d. staan in het rapport).
        let mut util = 1.0f32;
        for d in devs.children().filter(|d| d.tag() == "StereoGain" && is_on(*d)) {
            util *= d.val_f64("Gain/Manual").unwrap_or(1.0).clamp(0.0, 8.0) as f32;
            if d.val_bool("Mute/Manual") == Some(true) {
                util = 0.0;
            }
        }
        // EQ Eight in deze keten geldt voor elke klank erin (ook in geneste racks).
        let eqs: Vec<EqDevice> = devs.children().filter(|d| d.tag() == "Eq8" && is_on(*d)).filter_map(eq_device).filter(|e| !e.is_neutral()).collect();
        let pushed = eqs.len();
        self.eq_stack.extend(eqs);
        self.pad_chain_devices(devs, gain * util, note, depth, press);
        self.eq_stack.truncate(self.eq_stack.len() - pushed);
    }

    fn pad_chain_devices(&mut self, devs: Node<'_>, gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) {
        // Multi Effect vóór een Instrument Rack: per druk de volgende keten van dat rack.
        let mut cycle_next_rack = false;
        for d in devs.children().filter(|d| is_on(*d)) {
            match d.tag() {
                "OriginalSimpler" => {
                    if let Some(i) = self.simpler(d, gain) {
                        press.push(Action::PlaySample { sample: i });
                    }
                }
                "InstrumentGroupDevice" => {
                    let cycled = std::mem::take(&mut cycle_next_rack) && self.rack_cycle(d, gain, note, depth, press);
                    if cycled {
                        // Multi Effect zet de kiezer zelf na elke druk; een lijn op die kiezer is daar
                        // een opname van (Carol: elke wissel valt net na een druk) en volgt dus vanzelf.
                        let ids: Vec<String> = selector_ids(d).into_iter().filter(|id| self.envelopes.contains_key(id)).collect();
                        self.cycled_automations.extend(ids);
                    }
                    if !cycled && !self.rack_select(d, gain, note, depth, press) {
                        let chooser = d.val_f64("ChainSelector/Manual").unwrap_or(0.0).round() as i64;
                        self.rack_chains(d, gain, note, depth, chooser, press);
                    }
                }
                t if t.starts_with("MxDevice") => {
                    let name = device_name(d);
                    match kaskobi::identify(&name).kind {
                        Kind::AutoPage => {
                            if let Some((to, delay)) = kaskobi::auto_page(d) {
                                press.push(Action::SetPage { page: to, delay });
                            }
                        }
                        Kind::MultiEffect if kaskobi::multi_effect_cycles(d) => cycle_next_rack = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// De ketens van een Instrument Rack die klinken bij ketenkiezer `chooser`.
    fn rack_chains(&mut self, rack: Node<'_>, gain: f32, note: u8, depth: usize, chooser: i64, press: &mut Vec<Action>) {
        for b in branches(rack) {
            let (lo, hi) = key_range(b);
            let vel_hi = b.val_i64("ZoneSettings/VelocityRange/Max").unwrap_or(127);
            let in_selector = selector(b).is_none_or(|(s0, s1)| (s0..=s1).contains(&chooser));
            if !branch_audible(b) || !(lo..=hi).contains(&note) || vel_hi < 127 || !in_selector {
                continue;
            }
            if let Some(inner) = branch_devices(b) {
                self.pad_chain(inner, gain * branch_volume(b), note, depth + 1, press);
            }
        }
    }

    /// Multi Effect: elke druk zet de ketenkiezer op de volgende keten (in volgorde van hun
    /// kiezerbereik) en speelt die. Geeft `false` als het rack daar niet op ingericht is
    /// (minder dan twee ketens met een eigen kiezerwaarde); dan klinkt het rack zoals opgeslagen.
    fn rack_cycle(&mut self, rack: Node<'_>, gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) -> bool {
        let mut values: Vec<i64> = branches(rack).filter_map(|b| selector(b).map(|s| s.0)).filter(|v| (0..=127).contains(v)).collect();
        values.sort_unstable();
        values.dedup();
        if values.len() < 2 || values.len() > 64 {
            return false;
        }
        let mut variants = Vec::with_capacity(values.len());
        for v in values {
            let mut actions = Vec::new();
            self.rack_chains(rack, gain, note, depth, v, &mut actions);
            if actions.iter().any(|a| matches!(a, Action::Cycle { .. })) {
                return false;
            }
            variants.push(actions);
        }
        if variants.iter().filter(|v| !v.is_empty()).count() < 2 {
            return false;
        }
        press.push(Action::Cycle { variants });
        true
    }

    /// Geautomatiseerde ketenkiezer (direct of via een macro): per waarde die de lijn aanneemt de
    /// ketens die dan klinken, gekozen bij elke druk (`Action::Select`). `false` als de kiezer niet
    /// geautomatiseerd is of als dat niet past (dan klinkt het rack zoals opgeslagen).
    fn rack_select(&mut self, rack: Node<'_>, gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) -> bool {
        let Some((id, (initial, points))) = selector_ids(rack).into_iter().find_map(|id| self.envelopes.get(&id).cloned().map(|e| (id, e))) else { return false };
        let manual = rack.val_f64("ChainSelector/Manual").unwrap_or(0.0);
        let initial = initial.unwrap_or(manual);
        let mut values: Vec<i64> = std::iter::once(initial).chain(points.iter().map(|p| p.1)).map(|v| v.round() as i64).collect();
        // De beginwaarde eerst: die speelt ook bij vrij spelen.
        let first = values[0];
        values.sort_unstable();
        values.dedup();
        values.retain(|v| *v != first);
        values.insert(0, first);
        if values.len() < 2 {
            return false;
        }
        if values.len() > 64 {
            self.select_failed += 1;
            return false;
        }
        let mut variants = Vec::with_capacity(values.len());
        for &v in &values {
            let mut actions = Vec::new();
            self.rack_chains(rack, gain, note, depth, v, &mut actions);
            if actions.iter().any(|a| matches!(a, Action::Cycle { .. } | Action::Select { .. })) {
                self.select_failed += 1;
                return false;
            }
            variants.push(actions);
        }
        if variants.iter().all(|v| *v == variants[0]) {
            press.extend(variants.swap_remove(0));
            return true;
        }
        let automation = match self.selected_automations.get(&id) {
            Some(&i) => i,
            None => {
                let mut points = points;
                points.sort_by(|a, b| a.0.total_cmp(&b.0));
                self.project.automations.push(Automation { name: format!("Ketenkiezer {id}"), initial, points });
                let i = self.project.automations.len() - 1;
                self.selected_automations.insert(id, i);
                i
            }
        };
        press.push(Action::Select { automation, values, variants });
        self.select_pads += 1;
        true
    }

    /// Eén Drum Rack (één pagina): elke keten = één noot.
    fn drum_rack(&mut self, page: usize, drum: Node<'_>, outer_gain: f32) {
        for db in branches(drum) {
            let Some(rn) = db.val_i64("BranchInfo/ReceivingNote") else { continue };
            // Ableton bewaart 128 − noot.
            let note = 128 - rn;
            if !(0..=127).contains(&note) {
                continue;
            }
            let note = note as u8;
            // Een pad die er wel is maar niets doet (uit, of zonder klank): onthouden, zodat de
            // diagnose een druk erop niet als fout in de indeling ziet.
            if !branch_audible(db) {
                self.project.empty_pads.push(PadRef { page, note });
                continue;
            }
            let choke = db.val_i64("BranchInfo/ChokeGroup").unwrap_or(0).clamp(0, 16) as u8;
            let Some(devs) = branch_devices(db) else { continue };
            // De noot die de pad doorgeeft aan zijn keten (standaard C3 = 60).
            let sending = db.val_i64("BranchInfo/SendingNote").unwrap_or(60).clamp(0, 127) as u8;
            let mut press = Vec::new();
            self.pad_chain(devs, outer_gain * branch_volume(db), sending, 0, &mut press);
            if press.is_empty() {
                self.project.empty_pads.push(PadRef { page, note });
                continue;
            }
            let b = self.binding(page, note);
            b.choke = choke;
            // Geluid eerst, pagina daarna (zoals de keten in Ableton).
            press.sort_by_key(|a| matches!(a, Action::SetPage { .. }));
            b.press.extend(press);
        }
    }

    fn light_clip(&mut self, d: Node<'_>) -> Option<usize> {
        let name = device_name(d);
        let skip_silence = kaskobi::skips_silence(d, &name);
        self.light_file(d, d.find("MxDFullFileDrop")?, skip_silence)
    }

    /// MultiMIDI: de gevulde bestandsvakken (`dropfile1`, `dropfile2` …) op volgorde van hun nummer.
    fn multi_light_clips(&mut self, d: Node<'_>) -> Vec<usize> {
        let mut drops: Vec<(u32, Node<'_>)> = d
            .subtree()
            .filter(|n| n.tag() == "MxDFullFileDrop")
            .filter_map(|n| {
                let num = n.val("Name")?.strip_prefix("dropfile")?.parse().ok()?;
                Some((num, n))
            })
            .collect();
        drops.sort_by_key(|(num, _)| *num);
        drops.dedup_by_key(|(num, _)| *num);
        // Geen "stilte overslaan": het volgende bestand gaat verder waar het vorige ophield.
        drops.into_iter().take(64).filter_map(|(_, drop)| self.light_file(d, drop, false)).collect()
    }

    fn light_file(&mut self, d: Node<'_>, drop: Node<'_>, skip_silence: bool) -> Option<usize> {
        let (rel, abs) = file_ref(drop);
        let (rel, abs) = (rel.as_deref(), abs.as_deref());
        if rel.is_none_or(|r| r.is_empty()) && abs.is_none_or(|a| a.is_empty()) {
            return None;
        }
        let Some(src) = self.resolver.resolve(rel, abs) else {
            let shown = rel.filter(|r| !r.is_empty()).or(abs).unwrap_or("?").to_string();
            self.missing(&shown);
            return None;
        };
        let name = device_name(d);
        if name.to_ascii_lowercase().contains("midiext") {
            let (shift, other) = kaskobi::midiext_settings(d);
            if shift != 0 {
                self.midiext_shifted += 1;
            }
            if other {
                self.midiext_other += 1;
            }
        }
        if let Some(&known) = self.light_files.get(&src) {
            // Zelfde bestand: hergebruiken (met dezelfde "stilte overslaan").
            if let Some(i) = known
                && self.project.lights[i].skip_silence == skip_silence
            {
                return Some(i);
            }
        }
        let bytes = match std::fs::metadata(&src) {
            Ok(m) if m.len() <= self.limits.max_midi_bytes => std::fs::read(&src).ok()?,
            _ => {
                self.project.report.issue(Severity::Warning, format!("Lichtbestand {} is te groot en overgeslagen", src.display()));
                return None;
            }
        };
        let midi = match MidiFile::parse(&bytes, self.limits.max_midi_events) {
            Ok(m) => m,
            Err(e) => {
                let name = src.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                self.project.report.issue(Severity::Warning, format!("Lichtbestand {name} is beschadigd: {e}"));
                self.light_files.insert(src, None);
                return None;
            }
        };
        let mut events = Vec::with_capacity(midi.events.len());
        for e in &midi.events {
            let color = match e.kind {
                midifile::Kind::NoteOn => e.b,
                midifile::Kind::NoteOff => 0,
                _ => continue,
            };
            if note_to_pad(e.a).is_none() {
                self.lights_unplaced_notes += 1;
                continue;
            }
            if e.channel != 0 && color != 0 {
                self.lights_other_channels += 1;
            }
            events.push(LightEvent { tick: e.tick.min(u32::MAX as u64) as u32, note: e.a, color, rgb: None });
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            return None;
        }
        let name = src.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        self.project.lights.push(LightClip { name, ticks_per_beat: midi.ticks_per_beat.max(1), events, skip_silence, depth: None });
        let i = self.project.lights.len() - 1;
        self.light_files.insert(src, Some(i));
        Some(i)
    }

    /// Multi Effect vóór een MIDI Effect Rack in de lichtketen: per druk de volgende keten (op
    /// volgorde van kiezerwaarde), net als bij het geluid. Elke pad krijgt één `Cycle` met per
    /// kiezerwaarde de lichtacties van die keten. `false` als het rack er niet op ingericht is.
    fn light_rack_cycle(&mut self, page: usize, rack: Node<'_>, keys: u128) -> bool {
        let mut values: Vec<i64> = branches(rack).filter_map(|b| selector(b).map(|s| s.0)).filter(|v| (0..=127).contains(v)).collect();
        values.sort_unstable();
        values.dedup();
        if values.len() < 2 || values.len() > 64 {
            return false;
        }
        let notes: Vec<u8> = (0..=127u8).filter(|n| (keys >> n) & 1 == 1).collect();
        let mut per_note: HashMap<u8, Vec<Vec<Action>>> = HashMap::new();
        for &v in &values {
            let before: HashMap<u8, usize> = notes.iter().map(|&n| (n, self.bindings.get(&(page, n)).map_or(0, |b| b.press.len()))).collect();
            for b in branches(rack) {
                if !selector(b).is_none_or(|(s0, s1)| (s0..=s1).contains(&v)) {
                    continue;
                }
                let k = keys & range_mask(key_range(b));
                if k != 0
                    && let Some(inner) = branch_devices(b)
                {
                    self.lights(page, inner, k);
                }
            }
            for &n in &notes {
                let added = match self.bindings.get_mut(&(page, n)) {
                    Some(b) => b.press.split_off(before[&n].min(b.press.len())),
                    None => Vec::new(),
                };
                per_note.entry(n).or_default().push(added);
            }
        }
        for (n, variants) in per_note {
            if variants.iter().all(|v| v.is_empty()) {
                continue;
            }
            // Geneste wisselingen (Multi Effect in Multi Effect) worden niet ondersteund: dan alles tegelijk, zoals eerder.
            if variants.iter().flatten().any(|a| matches!(a, Action::Cycle { .. })) {
                self.binding(page, n).press.extend(variants.into_iter().flatten());
                continue;
            }
            self.binding(page, n).press.push(Action::Cycle { variants });
        }
        true
    }

    /// Depths Selector: de lichten die deze keten sinds `before` aan de noten gaf, in `depth` zetten.
    fn layer_lights(&mut self, page: usize, before: &[(u8, usize)], depth: Depth) {
        for &(n, from) in before {
            let Some(b) = self.bindings.get_mut(&(page, n)) else { continue };
            let mut added = b.press.split_off(from.min(b.press.len()));
            for a in &mut added {
                self.layer_action(a, depth);
            }
            if let Some(b) = self.bindings.get_mut(&(page, n)) {
                b.press.extend(added);
            }
        }
    }

    fn layer_action(&mut self, a: &mut Action, depth: Depth) {
        match a {
            Action::StartLight { clip } | Action::StopLight { clip } => *clip = self.layered_clip(*clip, depth),
            Action::Cycle { variants } | Action::Select { variants, .. } => {
                for a in variants.iter_mut().flatten() {
                    self.layer_action(a, depth);
                }
            }
            _ => {}
        }
    }

    /// Kopie van een lichtclip in een laag (één keer per clip en laag). Een clip die al in een
    /// laag staat (een Selector dieper in de keten) blijft zoals hij is.
    fn layered_clip(&mut self, clip: usize, depth: Depth) -> usize {
        if self.project.lights.get(clip).is_none_or(|c| c.depth.is_some()) {
            return clip;
        }
        if let Some(&i) = self.layered.get(&(clip, depth)) {
            return i;
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            self.flags.depths = true;
            return clip;
        }
        let mut copy = self.project.lights[clip].clone();
        copy.depth = Some(depth);
        self.project.lights.push(copy);
        let i = self.project.lights.len() - 1;
        self.layered.insert((clip, depth), i);
        i
    }

    /// Gegenereerde Resonator-clip voor één pad (één keer per vorm en noot).
    fn resonator_clip(&mut self, shape: resonator::Shape, note: u8) -> Option<usize> {
        if let Some(&i) = self.resonator_clips.get(&(shape, note)) {
            return Some(i);
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            return None;
        }
        let clip = resonator::clip(shape, note)?;
        self.project.lights.push(clip);
        let i = self.project.lights.len() - 1;
        self.resonator_clips.insert((shape, note), i);
        Some(i)
    }

    /// Lichteffecten in een keten voor de noten in `keys` (bit n = noot n): MIDI Launchers en
    /// Resonators. Een rack met alleen doorlatende Pitch-devices werkt als notenfilter voor wat
    /// erna komt: alleen noten binnen het toetsbereik van een van zijn ketens gaan door.
    fn lights(&mut self, page: usize, devices: Node<'_>, keys: u128) {
        // Hoeveel acties elke noot al had: wat er in deze keten bijkomt, kan een Depths Selector
        // verderop in een laag zetten.
        let before: Vec<(u8, usize)> = (0..=127u8).filter(|n| (keys >> n) & 1 == 1).map(|n| (n, self.bindings.get(&(page, n)).map_or(0, |b| b.press.len()))).collect();
        let mut keys = keys;
        let mut cycle_next_rack = false;
        for d in devices.children().filter(|d| is_on(*d)) {
            match d.tag() {
                "MidiEffectGroupDevice" => {
                    if let Some(pass) = note_filter(d) {
                        keys &= pass;
                        continue;
                    }
                    if std::mem::take(&mut cycle_next_rack) && self.light_rack_cycle(page, d, keys) {
                        continue;
                    }
                    for b in branches(d) {
                        let k = keys & range_mask(key_range(b));
                        if k == 0 {
                            continue;
                        }
                        if let Some(inner) = branch_devices(b) {
                            self.lights(page, inner, k);
                        }
                    }
                }
                t if t.starts_with("MxDevice") => {
                    let name = device_name(d);
                    let playable = |note: u8| (keys >> note) & 1 == 1 && note_to_pad(note).is_some() && !(100..=107).contains(&note);
                    match kaskobi::identify(&name).kind {
                        Kind::MidiLauncher => {
                            if let Some(clip) = self.light_clip(d) {
                                for note in (0..=127u8).filter(|&n| playable(n)) {
                                    self.binding(page, note).press.push(Action::StartLight { clip });
                                }
                            }
                        }
                        Kind::MultiMidi if kaskobi::multi_midi_cycles(d) => {
                            let clips = self.multi_light_clips(d);
                            let action = match clips.as_slice() {
                                [] => None,
                                [clip] => Some(Action::StartLight { clip: *clip }),
                                _ => Some(Action::Cycle { variants: clips.iter().map(|&clip| vec![Action::StartLight { clip }]).collect() }),
                            };
                            if let Some(action) = action {
                                for note in (0..=127u8).filter(|&n| playable(n)) {
                                    self.binding(page, note).press.push(action.clone());
                                }
                            }
                        }
                        Kind::Resonator => match resonator::shape(&name, &kaskobi::blob(d)) {
                            Ok(shape) => {
                                for note in (0..=127u8).filter(|&n| playable(n)) {
                                    if let Some(clip) = self.resonator_clip(shape, note) {
                                        self.binding(page, note).press.push(Action::StartLight { clip });
                                        self.resonator_pads += 1;
                                    }
                                }
                            }
                            Err(_) => self.flags.resonator = true,
                        },
                        Kind::MultiEffect if kaskobi::multi_effect_cycles(d) => cycle_next_rack = true,
                        Kind::GridFilter => self.flags.resonator = true,
                        Kind::Iris => self.flags.iris = true,
                        Kind::Depths if name.to_ascii_lowercase().contains("selector") => match kaskobi::depths_selector(d) {
                            Ok(Some(depth)) => {
                                self.layer_lights(page, &before, depth);
                                // De Selector stuurt de noten naar de Mixer, niet verder de keten in.
                                keys = 0;
                            }
                            Ok(None) => {}
                            Err(()) => self.flags.depths = true,
                        },
                        // Depths Mixer: wat er in deze keten nog zonder laag binnenkomt, valt in laag 0
                        // van zijn kanaal. De lagen zelf zitten in de speler.
                        Kind::Depths => match kaskobi::depths_mixer(d) {
                            Some(depth) => self.layer_lights(page, &before, depth),
                            None => self.flags.depths = true,
                        },
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

/// Automatisering van de ketenkiezer: doel-id, beginwaarde en de punten (tel, waarde).
struct ChainAutomation {
    id: String,
    initial: Option<f64>,
    points: Vec<(f64, f64)>,
}

/// Automatisering van de ketenkiezer van `rack` op `track`.
fn chain_automation(track: Node<'_>, rack: Node<'_>) -> Option<ChainAutomation> {
    let envs = track.path("AutomationEnvelopes/Envelopes")?;
    let (id, env) = selector_ids(rack).into_iter().find_map(|id| envs.children().find(|e| e.val("EnvelopeTarget/PointeeId") == Some(id.as_str())).map(|e| (id, e)))?;
    let (initial, points) = envelope_points(env)?;
    Some(ChainAutomation { id, initial, points })
}

/// Automatiseringsdoelen die de ketenkiezer van `rack` bepalen: de kiezer zelf en, als hij aan
/// een macro gekoppeld is, die macro. Ableton bewaart zo'n koppeling als KeyMidi op kanaal 16 met
/// het macronummer (Senorita: macro "Page", waarden = pagina).
fn selector_ids(rack: Node<'_>) -> Vec<String> {
    let direct = rack.path("ChainSelector/AutomationTarget").and_then(|n| n.attr("Id")).map(str::to_string);
    let macro_id = (rack.val_i64("ChainSelector/KeyMidi/Channel") == Some(16))
        .then(|| rack.val_i64("ChainSelector/KeyMidi/NoteOrController"))
        .flatten()
        .filter(|m| (0..16).contains(m))
        .and_then(|m| rack.path(&format!("MacroControls.{m}/AutomationTarget")))
        .and_then(|n| n.attr("Id"))
        .map(str::to_string);
    [direct, macro_id].into_iter().flatten().collect()
}

/// Beginwaarde (punt vóór tel 0) en punten (tel, waarde) van een automatiseringslijn.
type Envelope = (Option<f64>, Vec<(f64, f64)>);

fn envelope_points(env: Node<'_>) -> Option<Envelope> {
    let mut initial = None;
    let mut points = Vec::new();
    for e in env.path("Automation/Events")?.children() {
        let (Some(t), Some(v)) = (e.attr("Time").and_then(|x| x.parse::<f64>().ok()), e.attr("Value").and_then(|x| x.parse::<f64>().ok())) else { continue };
        if !t.is_finite() || !v.is_finite() {
            continue;
        }
        if t < 0.0 {
            initial = Some(v);
        } else {
            points.push((t, v));
        }
    }
    Some((initial, points))
}

/// Paginawissels uit ketenkiezer-automatisering (alleen echte wissels, in tijdsvolgorde).
fn page_changes(initial: Option<f64>, points: &[(f64, f64)], pages: usize) -> (usize, Vec<PageChange>) {
    let to_page = |v: f64| (v.round().max(0.0) as usize).min(pages.saturating_sub(1));
    let start = initial.map(to_page).unwrap_or(0);
    let mut cur = start;
    let mut out = Vec::new();
    for &(t, v) in points {
        let p = to_page(v);
        if p != cur {
            out.push(PageChange { beat: t, page: p });
            cur = p;
        }
    }
    (start, out)
}

/// Noten uit de arrangement-clips van een spoor (in tellen, absoluut in het arrangement).
fn arrangement_notes(track: Node<'_>) -> (Vec<TimelineNote>, Option<f64>) {
    let mut out = Vec::new();
    let mut first: Option<f64> = None;
    let Some(events) = track.path("DeviceChain/MainSequencer/ClipTimeable/ArrangerAutomation/Events") else { return (out, None) };
    for clip in events.children().filter(|c| c.tag() == "MidiClip") {
        if clip.val_bool("Disabled") == Some(true) {
            continue;
        }
        let Some(time) = clip.attr("Time").and_then(|t| t.parse::<f64>().ok()).filter(|t| t.is_finite()) else { continue };
        let length = (clip.val_f64("CurrentEnd").unwrap_or(time) - clip.val_f64("CurrentStart").unwrap_or(time)).max(0.0);
        let loop_start = clip.val_f64("Loop/LoopStart").unwrap_or(0.0);
        let loop_end = clip.val_f64("Loop/LoopEnd").unwrap_or(loop_start + length);
        let start_rel = clip.val_f64("Loop/StartRelative").unwrap_or(0.0);
        let looping = clip.val_bool("Loop/LoopOn").unwrap_or(false);
        first = Some(first.map_or(time, |f: f64| f.min(time)));
        let mut notes: Vec<(f64, f64, u8, u8)> = Vec::new();
        if let Some(kts) = clip.path("Notes/KeyTracks") {
            for kt in kts.children() {
                let Some(key) = kt.val_i64("MidiKey").filter(|k| (0..=127).contains(k)) else { continue };
                let Some(ns) = kt.child("Notes") else { continue };
                for n in ns.children().filter(|n| n.tag() == "MidiNoteEvent") {
                    if n.attr("IsEnabled") == Some("false") {
                        continue;
                    }
                    let t = n.attr("Time").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
                    let dur = n.attr("Duration").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
                    let vel = n.attr("Velocity").and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0).round().clamp(1.0, 127.0) as u8;
                    if let (Some(t), Some(dur)) = (t, dur) {
                        notes.push((t, dur, key as u8, vel));
                    }
                }
            }
        }
        // Afspelen vanaf LoopStart + StartRelative; met loop herhalen tot het einde van de clip.
        let mut pos = loop_start + start_rel;
        let mut cursor = time;
        let end = time + length;
        let mut guard = 0;
        while cursor < end && guard < 10_000 {
            guard += 1;
            let seg_end = if looping { loop_end } else { pos + (end - cursor) };
            for &(t, dur, key, vel) in &notes {
                if t >= pos && t < seg_end {
                    let beat = cursor + (t - pos);
                    if beat < end {
                        out.push(TimelineNote { beat, len: dur.min(end - beat), note: key, velocity: vel });
                    }
                }
            }
            if !looping || loop_end - loop_start <= 1e-6 {
                break;
            }
            cursor += seg_end - pos;
            pos = loop_start;
        }
    }
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.note.cmp(&b.note)));
    (out, first)
}

/// Zet een geparste Live Set om. `als_name` wordt de titel.
pub fn convert(doc: &Doc, resolver: &Resolver, limits: &Limits, als_name: &str) -> anyhow::Result<Converted> {
    let root = doc.root();
    if root.tag() != "Ableton" {
        anyhow::bail!("dit is geen Ableton Live Set");
    }
    let creator = root.attr("Creator").unwrap_or("Ableton Live").to_string();
    let Some(live) = root.child("LiveSet") else { anyhow::bail!("de Live Set is leeg") };
    let mut b = Builder {
        limits,
        resolver,
        project: Project { format_version: FORMAT_VERSION, ..Default::default() },
        assets: HashMap::new(),
        sample_keys: HashMap::new(),
        light_files: HashMap::new(),
        bindings: HashMap::new(),
        missing: Vec::new(),
        lights_unplaced_notes: 0,
        lights_other_channels: 0,
        midiext_shifted: 0,
        midiext_other: 0,
        resonator_clips: HashMap::new(),
        resonator_pads: 0,
        layered: HashMap::new(),
        flags: Flags::default(),
        eq_stack: Vec::new(),
        envelopes: HashMap::new(),
        selected_automations: HashMap::new(),
        select_pads: 0,
        select_failed: 0,
        cycled_automations: Default::default(),
    };
    let master = live.child("MasterTrack").or_else(|| live.child("MainTrack"));
    let tempo = master.and_then(|m| m.find("Tempo"));
    b.project.bpm = tempo.and_then(|t| t.val_f64("Manual")).filter(|t| (20.0..=999.0).contains(t)).unwrap_or(120.0).clamp(20.0, 400.0);
    if let Some(ev) = tempo.and_then(|t| t.path("ArrangerAutomation/Events"))
        && ev.children().count() > 1
    {
        b.project.report.issue(Severity::Info, "Het project heeft tempowijzigingen; PadPlay speelt op een vast tempo");
    }
    let tracks: Vec<Node<'_>> = live.child("Tracks").map(|t| t.children().collect()).unwrap_or_default();

    // ---- Devices in het hele project (rapport) ----
    let mut manager: Option<String> = None;
    for t in &tracks {
        let Some(devs) = track_devices(*t) else { continue };
        let on_tutorial = name_of(*t).to_ascii_lowercase().contains("tutorial");
        walk(devs, &mut |d| {
            let name = device_name(d);
            if d.tag().starts_with("MxDevice") {
                let a = kaskobi::adapter(d, &name);
                if name.to_ascii_lowercase().contains("midi manager") {
                    manager = Some(name.clone());
                }
                if a.kind == Kind::PageSwitcher {
                    let pages = kaskobi::blob_num(&kaskobi::blob(d), "Pages").map(|p| p.clamp(1.0, 8.0) as usize).unwrap_or(8);
                    b.flags.page_switcher_pages = Some(b.flags.page_switcher_pages.unwrap_or(0).max(pages));
                }
                if a.kind == Kind::SetNotes
                    && let Some(v) = kaskobi::set_notes_velocity(d)
                {
                    b.flags.guide_velocity = Some(v);
                }
                // Resonator v3.0 met een bekende vorm wordt nagebootst; per vorm een eigen regel,
                // zodat niet-nagebootste exemplaren apart in het rapport blijven staan.
                if a.kind == Kind::Resonator
                    && let Ok(shape) = resonator::shape(&name, &kaskobi::blob(d))
                {
                    let (label, note) = match shape {
                        resonator::Shape::Single => ("puls", "puls op de pad zelf; kleurreeks per helft gemeten in Ableton"),
                        resonator::Shape::Lines => ("lijn", "lijn vanaf de pad naar links en rechts; kleurreeks per helft gemeten in Ableton"),
                        resonator::Shape::Cross => ("kruis", "kruis rond de pad; kleurreeks en vorm per helft gemeten in Ableton"),
                    };
                    b.project.report.device(&format!("{name} ({label})"), Support::Approximated, note);
                    return;
                }
                b.project.report.device(&name, a.support, a.note);
            } else {
                let (support, note) = match d.tag() {
                    "OriginalSimpler" => (Support::Native, "klank per pad"),
                    "DrumGroupDevice" | "InstrumentGroupDevice" | "MidiEffectGroupDevice" | "AudioEffectGroupDevice" => (Support::Native, "pagina's en pads"),
                    "StereoGain" if utility_is_plain(d) => (Support::Native, "volume"),
                    "StereoGain" => {
                        b.flags.utility_extra = true;
                        (Support::Approximated, "alleen het volume; breedte, balans of mono niet")
                    }
                    "Limiter" => (Support::Approximated, "begrenzer met vooruitkijken en ingestelde release; Ableton's automatische release benaderd"),
                    "Eq8" if eq_device(d).is_some() => {
                        b.flags.eq = true;
                        (Support::Approximated, "filters volgens standaardformules; 48 dB-filters en Q benaderd")
                    }
                    "Eq8" => {
                        b.flags.eq_other = true;
                        (Support::Unsupported, "L/R- of M/S-stand wordt niet toegepast")
                    }
                    // Pitch op 0 over het hele notenbereik laat alles ongewijzigd door: zo'n keten dient
                    // alleen om (via het toetsbereik) te kiezen welke pads naar het volgende effect gaan.
                    "MidiPitcher" if pitcher_passes_through(d) => (Support::NotNeeded, "toonhoogte 0: alleen een notenfilter voor het volgende effect"),
                    "MidiPitcher" => (Support::Unsupported, "transponeert noten; wordt niet nagebootst"),
                    // Op het tutorialspoor met één vaste uitkomst: dat is de gidskleur van de tutorial.
                    "MidiVelocity" if on_tutorial && velocity_fixed(d).is_some() => {
                        b.flags.guide_velocity = velocity_fixed(d);
                        (Support::Native, "vaste aanslag op het tutorialspoor: gebruikt als gidskleur")
                    }
                    "MidiVelocity" => (Support::Unsupported, "past de aanslag (de lichtkleur) aan; wordt niet nagebootst"),
                    _ => (Support::Unsupported, "Ableton-effect wordt niet nagebootst"),
                };
                let name = if d.tag() == "MidiPitcher" && support == Support::Unsupported { format!("{name} (transponeert)") } else { name };
                if d.tag() == "Limiter" {
                    b.flags.limiter = true;
                }
                b.project.report.device(&name, support, note);
            }
        });
    }

    // ---- Audio: pagina-rack of één Drum Rack ----
    let named = |want: &str| tracks.iter().copied().find(|t| name_of(*t).eq_ignore_ascii_case(want));
    let has_drums = |t: Node<'_>| track_devices(t).is_some_and(|d| d.descendants("DrumGroupDevice").next().is_some());
    let audio_track = named("Audio Channel").filter(|t| has_drums(*t)).or_else(|| tracks.iter().copied().find(|t| has_drums(*t)));
    let mut page_names: Vec<(usize, String)> = Vec::new();
    // Ketenkiezers die PadPlay zelf volgt (hun automatisering = paginawissels).
    let mut page_racks: Vec<(Node<'_>, Node<'_>)> = Vec::new();
    if let Some(t) = audio_track {
        let devs = track_devices(t).expect("gecontroleerd");
        // Automatisering van dit spoor, voor geautomatiseerde ketenkiezers in de pads.
        if let Some(envs) = t.path("AutomationEnvelopes/Envelopes") {
            for e in envs.children() {
                if let (Some(id), Some(pts)) = (e.val("EnvelopeTarget/PointeeId"), envelope_points(e)) {
                    b.envelopes.insert(id.to_string(), pts);
                }
            }
        }
        // Na het optellen: spoor (devices + fader), de groepen eromheen, de master.
        let mut chain = vec![t];
        let mut group = t.val_i64("TrackGroupId").unwrap_or(-1);
        while group >= 0 && chain.len() < 16 {
            let Some(g) = tracks.iter().copied().find(|x| x.tag() == "GroupTrack" && x.attr("Id").and_then(|v| v.parse::<i64>().ok()) == Some(group)) else { break };
            chain.push(g);
            group = g.val_i64("TrackGroupId").unwrap_or(-1);
        }
        chain.extend(master);
        let (stages, limiters) = bus_chain(&chain);
        b.project.bus = stages;
        b.flags.bus_limiters = limiters;
        let gain = 1.0;
        let paged = devs.children().find(|d| d.tag() == "InstrumentGroupDevice" && branches(*d).any(|br| branch_devices(br).is_some_and(|x| contains_tag(x, "DrumGroupDevice"))));
        if let Some(rack) = paged {
            page_racks.push((t, rack));
            for (page, br) in page_branches(rack, limits.max_pages) {
                if !branch_audible(br) {
                    continue;
                }
                page_names.push((page, name_of(br)));
                let Some(inner) = branch_devices(br) else { continue };
                let g = gain * branch_volume(br);
                for drum in inner.children().filter(|d| d.tag() == "DrumGroupDevice" && is_on(*d)) {
                    b.drum_rack(page, drum, g);
                }
            }
        } else if let Some(drum) = devs.descendants("DrumGroupDevice").next() {
            page_names.push((0, name_of(t)));
            b.drum_rack(0, drum, gain);
        }
    }
    let n_pages = page_names.iter().map(|p| p.0 + 1).max().unwrap_or(1).max(1);
    b.project.pages = (0..n_pages)
        .map(|i| {
            let name = page_names.iter().find(|p| p.0 == i).map(|p| p.1.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Pagina {}", i + 1));
            Page { name }
        })
        .collect();

    // ---- Lichten ----
    let has_launchers = |t: Node<'_>| track_devices(t).is_some_and(|d| d.descendants("MxDFullFileDrop").next().is_some());
    let light_track = named("Lights Channel").or_else(|| tracks.iter().copied().find(|t| Some(*t) != audio_track && has_launchers(*t)));
    if let Some(t) = light_track
        && let Some(devs) = track_devices(t)
    {
        let paged = devs.children().find(|d| d.tag() == "MidiEffectGroupDevice" && page_branches(*d, limits.max_pages).len() > 1);
        if let Some(rack) = paged {
            page_racks.push((t, rack));
            for (page, br) in page_branches(rack, limits.max_pages) {
                if page < n_pages
                    && let Some(inner) = branch_devices(br)
                {
                    b.lights(page, inner, u128::MAX);
                }
            }
        } else {
            b.lights(0, devs, u128::MAX);
        }
    }

    // ---- Paginaknoppen ----
    if let Some(pages) = b.flags.page_switcher_pages {
        for i in 0..pages.min(n_pages).min(8) {
            b.project.page_buttons.push(PageButton { note: 100 + i as u8, page: i });
        }
    }

    // ---- Tijdlijnen ----
    let tutorial_track = tracks.iter().copied().find(|t| name_of(*t).to_ascii_lowercase().contains("tutorial") && Some(*t) != audio_track);
    let (perf, perf_first) = audio_track.map(arrangement_notes).unwrap_or_default();
    let (tut, tut_first) = tutorial_track.map(arrangement_notes).unwrap_or_default();
    let origin = [perf_first, tut_first].into_iter().flatten().fold(f64::INFINITY, f64::min);
    let origin = if origin.is_finite() { origin } else { 0.0 };
    let shift = |v: Vec<TimelineNote>| -> Vec<TimelineNote> {
        v.into_iter()
            .map(|mut n| {
                n.beat = (n.beat - origin).max(0.0);
                n
            })
            .collect()
    };
    // Geautomatiseerde ketenkiezers in de pads: zelfde tellen als de tijdlijnen.
    for a in &mut b.project.automations {
        for p in &mut a.points {
            p.0 -= origin;
        }
    }
    // Paginawissels in het arrangement (automatisering van de ketenkiezer van het audiorack).
    let mut handled: Vec<String> = b.selected_automations.keys().chain(&b.cycled_automations).cloned().collect();
    let mut auto_pages: Option<(usize, Vec<PageChange>)> = None;
    for (i, (t, rack)) in page_racks.iter().enumerate() {
        if let Some(ca) = chain_automation(*t, *rack) {
            handled.push(ca.id);
            if i == 0 {
                let (start, mut changes) = page_changes(ca.initial, &ca.points, n_pages);
                for c in &mut changes {
                    c.beat = (c.beat - origin).max(0.0);
                }
                auto_pages = Some((start, changes));
            }
        }
    }
    if !perf.is_empty() {
        let (start_page, page_changes) = auto_pages.clone().unwrap_or((0, Vec::new()));
        b.project.timelines.push(Timeline {
            name: "Uitvoering (arrangement)".into(),
            kind: TimelineKind::Performance,
            origin: Origin::Original,
            start_page,
            notes: shift(perf),
            guide_color: None,
            page_changes,
        });
    }
    if !tut.is_empty() {
        b.project.timelines.push(Timeline {
            name: "Tutorial".into(),
            kind: TimelineKind::Tutorial,
            origin: Origin::Original,
            start_page: 0,
            notes: shift(tut),
            guide_color: b.flags.guide_velocity,
            page_changes: Vec::new(),
        });
    }
    // Overige automatisering (niet constant) wordt niet afgespeeld.
    let mut automation = 0usize;
    for t in &tracks {
        let Some(envs) = t.path("AutomationEnvelopes/Envelopes") else { continue };
        for e in envs.children() {
            if e.val("EnvelopeTarget/PointeeId").is_some_and(|id| handled.iter().any(|h| h == id)) {
                continue;
            }
            let values: Vec<&str> = e.path("Automation/Events").map(|ev| ev.children().filter_map(|x| x.attr("Value")).collect()).unwrap_or_default();
            if values.windows(2).any(|w| w[0] != w[1]) {
                automation += 1;
            }
        }
    }
    let followed = auto_pages.as_ref().map(|a| a.1.len()).unwrap_or(0);

    // ---- Afronden ----
    let mut bindings: Vec<Binding> = b.bindings.drain().map(|(_, v)| v).filter(|v| v.page < n_pages).collect();
    bindings.sort_by_key(|x| (x.page, x.note));
    if bindings.len() > limits.max_bindings {
        anyhow::bail!("het project heeft meer dan {} pads met acties", limits.max_bindings);
    }
    b.project.bindings = bindings;
    // Lege pads die toch iets doen (bijv. alleen licht) zijn niet leeg.
    let mut empty = std::mem::take(&mut b.project.empty_pads);
    empty.retain(|e| e.page < n_pages && b.project.binding(e.page, e.note).is_none());
    empty.sort_by_key(|e| (e.page, e.note));
    empty.dedup();
    b.project.empty_pads = empty;
    let mut assets: Vec<Asset> = b.assets.iter().map(|(s, d)| Asset { source: s.clone(), dest: d.clone() }).collect();
    assets.sort_by(|a, c| a.dest.cmp(&c.dest));
    let title = als_name.trim_end_matches(".als").trim().to_string();
    let source = match &manager {
        Some(m) => format!("{creator} · {m}"),
        None => creator.clone(),
    };
    b.project.meta = Meta { title, source, source_format: SourceFormat::AbletonLive, ..Default::default() };
    b.project.report.missing_files = b.missing.clone();
    report(&mut b, audio_track.is_some(), automation, followed);
    // Lichtclips die alleen nog als laagkopie gebruikt worden, hoeven niet mee.
    b.project.drop_unused_lights();
    Ok(Converted { project: b.project, assets })
}

fn report(b: &mut Builder<'_>, has_audio_track: bool, automation: usize, followed_pages: usize) {
    let mut report = std::mem::take(&mut b.project.report);
    let p = &b.project;
    let sound_pads = p.bindings.iter().filter(|x| x.press_actions().any(|a| matches!(a, Action::PlaySample { .. }))).count();
    let missing = report.missing_files.len();
    let r = &mut report;
    // Audio
    if !has_audio_track || (p.samples.is_empty() && missing == 0) {
        r.area(AREA_AUDIO, Level::Absent, "Geen Drum Rack met samples gevonden");
    } else if p.samples.is_empty() {
        r.area(AREA_AUDIO, Level::None, format!("Alle {missing} samples ontbreken"));
    } else if missing > 0 {
        r.area(AREA_AUDIO, Level::Partial, format!("{} klanken, {missing} bestanden ontbreken", p.samples.len()));
    } else {
        r.area(AREA_AUDIO, Level::Full, format!("{} klanken", p.samples.len()));
    }
    // Pads
    if sound_pads == 0 {
        r.area(AREA_PADS, if has_audio_track { Level::None } else { Level::Absent }, "Geen pads met geluid");
    } else {
        r.area(AREA_PADS, Level::Full, format!("{sound_pads} pads met geluid over {} pagina's", p.pages.len()));
    }
    // Pagina's
    let auto = p.bindings.iter().filter(|x| x.press_actions().any(|a| matches!(a, Action::SetPage { .. }))).count();
    if p.pages.len() <= 1 {
        r.area(AREA_PAGES, Level::Full, "Eén pagina");
    } else if p.page_buttons.is_empty() {
        r.area(AREA_PAGES, Level::Partial, format!("{} pagina's, maar geen paginawisselaar gevonden{}", p.pages.len(), if auto > 0 { "; alleen automatisch wisselen" } else { "" }));
    } else {
        r.area(AREA_PAGES, Level::Full, format!("{} pagina's via de rechterkolom{}", p.pages.len(), if auto > 0 { format!(", {auto} pads wisselen automatisch") } else { String::new() }));
    }
    // Lichten
    // Kopieën in een Depths-laag tellen niet als eigen bestand.
    let originals = p.lights.len() - b.resonator_clips.len() - b.layered.len();
    if p.lights.is_empty() {
        r.area(AREA_LIGHTS, Level::Absent, "Geen originele lichtbestanden");
    } else {
        let mut notes: Vec<String> = Vec::new();
        if b.resonator_pads > 0 {
            notes.push(format!("Resonator nagebootst op {} pads (vorm uit het project, kleur en snelheid benaderd)", b.resonator_pads));
        }
        if b.flags.resonator {
            notes.push(if b.resonator_pads > 0 { "overige Resonator-instellingen worden niet nagebootst" } else { "Resonator-rimpeleffecten worden niet nagebootst" }.into());
        }
        if b.flags.iris {
            notes.push("Iris-kleureffecten worden niet nagebootst".into());
        }
        if b.flags.depths {
            notes.push("niet alle Depths-lichtlagen gelezen; daar wint de laatste kleur".into());
        }
        if !b.layered.is_empty() {
            let layers: std::collections::BTreeSet<Depth> = b.layered.keys().map(|(_, d)| *d).collect();
            let n = layers.len();
            notes.push(format!("Depths-lichtlagen nagebootst ({n} {}, afgeleid uit de patch)", if n == 1 { "laag" } else { "lagen" }));
        }
        if b.lights_other_channels > 0 {
            notes.push("knipperen/pulseren getoond als vaste kleur".into());
        }
        let resonator = |c: usize| b.resonator_clips.values().any(|&g| g == c);
        let is_generated = |c: usize| resonator(c) || b.layered.iter().any(|(&(src, _), &copy)| copy == c && resonator(src));
        let lit = p.bindings.iter().filter(|x| x.press_actions().any(|a| matches!(a, Action::StartLight { clip } if !is_generated(*clip)))).count();
        let detail = format!("{originals} originele lichtbestanden op {lit} pads{}{}", if notes.is_empty() { "" } else { "; " }, notes.join("; "));
        r.area(AREA_LIGHTS, if notes.is_empty() { Level::Full } else { Level::Partial }, detail);
    }
    if b.midiext_shifted > 0 {
        r.issue(Severity::Warning, format!("{} MIDIext-lichten hebben een verschuiving (Shift); PadPlay speelt ze onverschoven", b.midiext_shifted));
    }
    if b.midiext_other > 0 {
        r.issue(Severity::Info, format!("{} MIDIext-lichten gebruiken een afspeelinstelling die PadPlay niet kent; ze spelen met de standaardinstelling", b.midiext_other));
    }
    if b.lights_unplaced_notes > 0 {
        r.issue(Severity::Info, format!("{} lichtgebeurtenissen gebruiken knoppen die op deze Launchpad-indeling geen bekende plek hebben en worden niet getoond", b.lights_unplaced_notes));
    }
    // Tutorial / automatisch spelen
    match p.timeline(TimelineKind::Tutorial) {
        Some(t) => {
            let guide = t.guide_color.map(|c| format!(", gidskleur {c} uit het project")).unwrap_or_default();
            r.area(AREA_TUTORIAL, Level::Full, format!("Originele tutorial: {} noten{guide}", t.notes.len()));
        }
        None => r.area(AREA_TUTORIAL, Level::Absent, "Geen tutorial in het project"),
    }
    match p.timeline(TimelineKind::Performance).or(p.timeline(TimelineKind::Tutorial)) {
        Some(t) => r.area(AREA_AUTOPLAY, Level::Full, format!("Originele arrangement-clip: {} drukken", t.notes.len())),
        None => r.area(AREA_AUTOPLAY, Level::Absent, "Geen arrangement-clip om af te spelen"),
    }
    // Audio-effecten
    let mut fx: Vec<String> = Vec::new();
    if b.flags.eq {
        fx.push("EQ Eight toegepast (benaderd)".into());
    }
    if b.flags.eq_other {
        fx.push("EQ Eight in L/R- of M/S-stand niet toegepast".into());
    }
    if b.flags.utility_extra {
        fx.push("Utility: alleen volume".into());
    }
    if b.flags.bus_limiters > 0 {
        fx.push(format!("{} Limiter(s) na het optellen nagebootst (release benaderd)", b.flags.bus_limiters));
    } else if b.flags.limiter {
        fx.push("Limiter buiten het audiospoor niet toegepast".into());
    }
    if fx.is_empty() {
        r.area(AREA_AUDIO_FX, Level::Absent, "Geen audio-effecten (of alleen volume)");
    } else {
        r.area(AREA_AUDIO_FX, Level::Partial, fx.join("; "));
    }
    let mut followed: Vec<String> = Vec::new();
    if followed_pages > 0 {
        followed.push(format!("{followed_pages} paginawissels uit het arrangement worden gevolgd"));
    }
    if b.select_pads > 0 {
        followed.push(format!("{} ketenkiezer(s) in {} pads volgen hun automatisering", b.selected_automations.len(), b.select_pads));
    }
    if !b.cycled_automations.is_empty() {
        followed.push(format!("{} lijn(en) op ketenkiezers zijn opnames van Multi Effect en volgen uit het wisselen per druk", b.cycled_automations.len()));
    }
    let followed = followed.join("; ");
    match (automation, followed.is_empty()) {
        (0, true) => r.area(AREA_AUTOMATION, Level::Absent, "Geen automatisering"),
        (0, false) => r.area(AREA_AUTOMATION, Level::Full, followed),
        (n, true) => r.area(AREA_AUTOMATION, Level::None, format!("{n} automatiseringslijnen worden niet afgespeeld")),
        (n, false) => r.area(AREA_AUTOMATION, Level::Partial, format!("{followed}; {n} andere automatiseringslijnen niet")),
    }
    if b.select_failed > 0 {
        r.issue(Severity::Warning, format!("{} geautomatiseerde ketenkiezer(s) konden niet gevolgd worden; die racks klinken zoals opgeslagen", b.select_failed));
    }
    if b.flags.transposed {
        r.issue(Severity::Warning, "Sommige samples zijn getransponeerd; PadPlay speelt ze op de oorspronkelijke toonhoogte");
    }
    if b.flags.warped {
        r.issue(Severity::Info, "Sommige samples gebruiken warping; PadPlay speelt ze zonder warping");
    }
    if b.flags.sliced {
        r.issue(Severity::Warning, "Simpler in Slicing-modus wordt als één klank gespeeld");
    }
    if b.flags.multisample {
        r.issue(Severity::Warning, "Simpler met meerdere samples: alleen de eerste wordt gebruikt");
    }
    for m in r.missing_files.clone() {
        r.issue(Severity::Warning, format!("Ontbreekt: {m}"));
    }
    r.finish();
    b.project.report = report;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Zelfgemaakte mini-Set voor importtests (ook in CI): één pagina, pad 36 speelt
    /// `sample` en start het lichtbestand `light` via een MIDI Launcher.
    pub(crate) fn mini_set(sample: &str, light: &str) -> String {
        let launcher = mx("MIDI Launcher", r#"<MxDIntParameter><Name Value="Skip Silence"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>"#, r#"{"Load MIDI":[0]}"#)
            .replace("<ParameterList>", &format!(r#"<MxDFullFileDrop><FileRef><RelativePath Value="{light}"/></FileRef></MxDFullFileDrop><ParameterList>"#));
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" Creator="PadPlay test fixture"><LiveSet><Tracks>
<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain><DeviceChain><Devices><InstrumentGroupDevice><Branches><InstrumentBranch><Name><EffectiveName Value="Page 1"/></Name><BranchSelectorRange><Min Value="0"/><Max Value="0"/></BranchSelectorRange><DeviceChain><MidiToAudioDeviceChain><Devices><DrumGroupDevice><Branches>{}</Branches></DrumGroupDevice></Devices></MidiToAudioDeviceChain></DeviceChain></InstrumentBranch></Branches></InstrumentGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack>
<MidiTrack><Name><EffectiveName Value="Lights Channel"/></Name><DeviceChain><DeviceChain><Devices><MidiEffectGroupDevice><Branches><MidiEffectBranch><BranchSelectorRange><Min Value="0"/><Max Value="0"/></BranchSelectorRange><DeviceChain><MidiToMidiDeviceChain><Devices><MidiEffectGroupDevice><Branches><MidiEffectBranch><ZoneSettings><KeyRange><Min Value="36"/><Max Value="36"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{launcher}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch></Branches></MidiEffectGroupDevice></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch></Branches></MidiEffectGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack>
</Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#,
            drum_branch(36, 0, &simpler(sample, 959))
        )
    }

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn hex(s: &str) -> String {
        s.bytes().map(|b| format!("{b:02X}")).collect::<String>() + "00"
    }

    fn mx(patch: &str, extra: &str, blob: &str) -> String {
        format!(
            r#"<MxDeviceMidiEffect><On><Manual Value="true"/></On><PatchSlot><Value><MxDPatchRef><FileRef><RelativePath Value="Presets/{patch}.amxd"/></FileRef></MxDPatchRef></Value></PatchSlot><ParameterList>{extra}</ParameterList><BlobSlot><Value><MxDBlob><Blob>{}</Blob></MxDBlob></Value></BlobSlot></MxDeviceMidiEffect>"#,
            hex(blob)
        )
    }

    fn simpler(file: &str, end: u32) -> String {
        format!(
            r#"<OriginalSimpler><Player><MultiSampleMap><SampleParts><MultiSamplePart><SampleStart Value="0"/><SampleEnd Value="{end}"/><Volume Value="1"/><SampleRef><FileRef><RelativePath Value="{file}"/><Path Value="/Users/x/{file}"/></FileRef><DefaultDuration Value="{}"/><DefaultSampleRate Value="44100"/></SampleRef></MultiSamplePart></SampleParts></MultiSampleMap></Player><VolumeAndPan><Volume><Manual Value="-12"/></Volume><VolumeVelScale><Manual Value="0.35"/></VolumeVelScale><OneShotEnvelope><SustainMode><Manual Value="0"/></SustainMode></OneShotEnvelope></VolumeAndPan><Globals><PlaybackMode Value="1"/></Globals></OriginalSimpler>"#,
            end + 1
        )
    }

    fn drum_branch(note: u8, choke: u8, devices: &str) -> String {
        format!(
            r#"<DrumBranch><DeviceChain><MidiToAudioDeviceChain><Devices>{devices}</Devices></MidiToAudioDeviceChain></DeviceChain><MixerDevice><Volume><Manual Value="1"/></Volume></MixerDevice><BranchInfo><ReceivingNote Value="{}"/><ChokeGroup Value="{choke}"/></BranchInfo></DrumBranch>"#,
            128 - note as i32
        )
    }

    /// Een klein project in Kaskobi-stijl: 2 pagina's, lichten, tutorial.
    fn sample_set() -> String {
        let p1 = format!(
            "{}{}",
            drum_branch(36, 1, &simpler("Samples/a.wav", 99)),
            drum_branch(37, 0, &format!("{}{}", mx("Auto-Page", "", r#"{"live.numbox":[2],"live.numbox[43]":[7],"live.text[39]":[1]}"#), simpler("Samples/b.wav", 49)))
        );
        let p2 = drum_branch(36, 1, &simpler("Samples/missing.wav", 10));
        let page = |i: u8, name: &str, drums: &str| {
            format!(
                r#"<InstrumentBranch><Name><EffectiveName Value="{name}"/></Name><BranchSelectorRange><Min Value="{i}"/><Max Value="{i}"/></BranchSelectorRange><DeviceChain><MidiToAudioDeviceChain><Devices><DrumGroupDevice><Branches>{drums}</Branches></DrumGroupDevice></Devices></MidiToAudioDeviceChain></DeviceChain></InstrumentBranch>"#
            )
        };
        let launcher = |lo: u8, hi: u8, file: &str| {
            format!(
                r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{lo}"/><Max Value="{hi}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                mx("MIDI Launcher", r#"<MxDIntParameter><Name Value="Skip Silence"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>"#, r#"{"Load MIDI":[0]}"#)
                    .replace("<ParameterList>", &format!(r#"<MxDFullFileDrop><FileRef><RelativePath Value="{file}"/></FileRef></MxDFullFileDrop><ParameterList>"#))
            )
        };
        let light_page = |i: u8, inner: &str| {
            format!(
                r#"<MidiEffectBranch><BranchSelectorRange><Min Value="{i}"/><Max Value="{i}"/></BranchSelectorRange><DeviceChain><MidiToMidiDeviceChain><Devices><MidiEffectGroupDevice><Branches>{inner}</Branches></MidiEffectGroupDevice></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let clip = r#"<MidiClip Time="4"><CurrentStart Value="4"/><CurrentEnd Value="20"/><Loop><LoopStart Value="0"/><LoopEnd Value="16"/><StartRelative Value="0"/><LoopOn Value="false"/></Loop><Notes><KeyTracks>
            <KeyTrack><MidiKey Value="36"/><Notes><MidiNoteEvent Time="0" Duration="0.25" Velocity="127" IsEnabled="true"/><MidiNoteEvent Time="2" Duration="0.25" Velocity="127" IsEnabled="false"/></Notes></KeyTrack>
            <KeyTrack><MidiKey Value="101"/><Notes><MidiNoteEvent Time="4" Duration="4" Velocity="127" IsEnabled="true"/></Notes></KeyTrack>
            </KeyTracks></Notes></MidiClip>"#;
        let seq = format!(r#"<MainSequencer><ClipTimeable><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></ClipTimeable></MainSequencer>"#);
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" Creator="Ableton Live 11.3.43"><LiveSet><Tracks>
<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain>{seq}<Mixer><Volume><Manual Value="1"/></Volume></Mixer><DeviceChain><Devices>{}<InstrumentGroupDevice><Branches>{}{}</Branches></InstrumentGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack>
<MidiTrack><Name><EffectiveName Value="Lights Channel"/></Name><DeviceChain><DeviceChain><Devices><MidiEffectGroupDevice><Branches>{}{}</Branches></MidiEffectGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack>
<MidiTrack><Name><EffectiveName Value="Tutorial Channel"/></Name><DeviceChain>{seq}<DeviceChain><Devices>{}</Devices></DeviceChain></DeviceChain></MidiTrack>
<MidiTrack><Name><EffectiveName Value="Setup"/></Name><DeviceChain><DeviceChain><Devices>{}{}</Devices></DeviceChain></DeviceChain></MidiTrack>
</Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="174"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#,
            mx("Page Switcher", "", r#"{"Pages":[8],"Release Trigger":[1]}"#),
            page(0, "Page 1", &p1),
            page(1, "Page 2", &p2),
            light_page(0, &format!("{}{}", launcher(36, 36, "Lights/a1.mid"), launcher(0, 127, "Lights/all.mid"))),
            light_page(1, &launcher(36, 36, "Lights/b1.mid")),
            mx("Set Notes", r#"<MxDIntParameter><Name Value="Velocity"/><Timeable><Manual Value="86"/></Timeable></MxDIntParameter>"#, r#"{"Set Velocity":[1]}"#),
            mx("MIDI Manager v7.0", "", "{}"),
            mx("Mystery Device", "", "{}"),
        )
    }

    /// Audio-effecten zoals in de vijf projecten: Limiter op spoor, groep en master (met faders
    /// ertussen), EQ Eight en Utility in de keten van een pad.
    #[test]
    fn limiters_eq_and_utility_follow_ableton_order() {
        let lim = |g: f64| {
            format!(
                r#"<Limiter><On><Manual Value="true"/></On><Gain><Manual Value="{g}"/></Gain><Ceiling><Manual Value="-0.3000000119"/></Ceiling><Release><Manual Value="300"/></Release><AutoRelease><Manual Value="true"/></AutoRelease><Lookahead><Manual Value="1"/></Lookahead></Limiter>"#
            )
        };
        let band = |i: u8, on: bool, mode: u8, freq: f64, gain: f64, q: f64| {
            format!(
                r#"<Bands.{i}><ParameterA><IsOn><Manual Value="{on}"/></IsOn><Mode><Manual Value="{mode}"/></Mode><Freq><Manual Value="{freq}"/></Freq><Gain><Manual Value="{gain}"/></Gain><Q><Manual Value="{q}"/></Q></ParameterA></Bands.{i}>"#
            )
        };
        let eq = format!(
            r#"<Eq8><On><Manual Value="true"/></On><Mode_global Value="0"/><GlobalGain><Manual Value="0"/></GlobalGain><Scale><Manual Value="1"/></Scale>{}{}{}</Eq8>"#,
            band(0, true, 0, 2665.64673, 0.0, 0.3948532343),
            band(1, true, 3, 200.0, 0.0, 0.7071067095),
            band(3, true, 5, 10886.3604, -6.57024813, 0.7071067095)
        );
        let util = r#"<StereoGain><On><Manual Value="true"/></On><Gain><Manual Value="0.5"/></Gain><StereoWidth><Manual Value="1"/></StereoWidth><Balance><Manual Value="0"/></Balance></StereoGain>"#;
        let set = mini_set("Samples/a.wav", "Lights/x.mid")
            .replacen("<OriginalSimpler>", &format!("{eq}{util}<OriginalSimpler>"), 1)
            .replacen("<Devices><InstrumentGroupDevice>", &format!("<Devices>{}<InstrumentGroupDevice>", lim(3.0)), 1)
            .replace(
                r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain>"#,
                r#"<MidiTrack Id="5"><Name><EffectiveName Value="Audio Channel"/></Name><TrackGroupId Value="9"/><DeviceChain><Mixer><Volume><Manual Value="0.5"/></Volume></Mixer>"#,
            )
            .replace(
                "<Tracks>",
                &format!(r#"<Tracks><GroupTrack Id="9"><Name><EffectiveName Value="Audio Group"/></Name><TrackGroupId Value="-1"/><DeviceChain><Mixer><Volume><Manual Value="1"/></Volume></Mixer><DeviceChain><Devices>{}</Devices></DeviceChain></DeviceChain></GroupTrack>"#, lim(2.0)),
            )
            .replace("<MasterTrack><DeviceChain><Mixer>", &format!(r#"<MasterTrack><DeviceChain><DeviceChain><Devices>{}</Devices></DeviceChain><Mixer><Volume><Manual Value="0.8"/></Volume>"#, lim(0.0)));
        let dir = std::env::temp_dir().join(format!("padplay-fx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let c = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Fx.als").unwrap();
        let p = &c.project;
        let db = |d: f32| 10f32.powf(d / 20.0);
        let gains: Vec<f32> = p.bus.iter().map(|s| s.gain).collect();
        let want = [db(3.0), 0.5 * db(2.0), 1.0, 0.8];
        assert_eq!(gains.len(), 4, "{:?}", p.bus);
        assert!(gains.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{gains:?}");
        assert_eq!(p.bus.iter().filter(|s| s.limiter.is_some()).count(), 3);
        let l = p.bus[0].limiter.unwrap();
        assert!((l.ceiling_db + 0.3).abs() < 1e-4 && l.lookahead_ms == 3.0 && l.release_ms == 300.0 && l.auto_release);
        // Klank: Simpler −12 dB × Utility 0,5; spoorvolume en Limiter zitten nu in de keten.
        let s = &p.samples[0];
        assert!((s.gain - 0.251 * 0.5).abs() < 0.005, "{}", s.gain);
        assert_eq!(s.eq.len(), 1);
        assert_eq!(s.eq[0].bands.len(), 3);
        assert_eq!((s.eq[0].bands[0].mode, s.eq[0].bands[2].mode), (0, 5));
        assert!((s.eq[0].bands[2].gain_db + 6.57).abs() < 0.01);
        let dev = |n: &str| p.report.devices.iter().find(|d| d.name == n).map(|d| d.support);
        assert_eq!(dev("Utility"), Some(Support::Native));
        assert_eq!(dev("EQ Eight"), Some(Support::Approximated));
        let fx = p.report.areas.iter().find(|a| a.name == AREA_AUDIO_FX).unwrap();
        assert!(fx.detail.contains("3 Limiter"), "{}", fx.detail);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn converts_a_kaskobi_style_set() {
        let dir = std::env::temp_dir().join(format!("padplay-als-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Samples/Elders/b.wav", b"RIFF");
        write(&dir, "Lights/a1.mid", &midifile::tests::build(&[(0, 0x90, 36, 5), (96, 0x80, 36, 0), (100, 0x90, 12, 3)]));
        write(&dir, "Lights/all.mid", &midifile::tests::build(&[(10, 0x90, 99, 45)]));
        // b1.mid ontbreekt bewust.
        let doc = Doc::parse(sample_set().as_bytes(), &Limits::default()).unwrap();
        let resolver = Resolver::new(&dir);
        let c = convert(&doc, &resolver, &Limits::default(), "Song.als").unwrap();
        let p = &c.project;
        assert_eq!(p.meta.title, "Song");
        assert!(p.meta.source.contains("MIDI Manager v7.0"));
        assert_eq!(p.bpm, 174.0);
        assert_eq!(p.pages.len(), 2);
        assert_eq!(p.pages[1].name, "Page 2");
        assert_eq!(p.page_buttons.len(), 2);
        assert_eq!(p.page_buttons[1], PageButton { note: 101, page: 1 });
        // a.wav: -12 dB, eind inclusief.
        let b36 = p.binding(0, 36).unwrap();
        assert_eq!(b36.choke, 1);
        let Action::PlaySample { sample } = b36.press[0] else { panic!("eerst geluid") };
        let s = &p.samples[sample];
        assert_eq!((s.start, s.end), (0, 100));
        assert!((s.gain - 0.251).abs() < 0.01);
        assert!(!s.gate);
        assert_eq!(s.file, "assets/Samples/a.wav");
        // b.wav werd op naam gevonden (andere map dan opgegeven).
        let b37 = p.binding(0, 37).unwrap();
        assert!(matches!(b37.press[0], Action::PlaySample { .. }));
        assert!(b37.press.iter().any(|a| matches!(a, Action::SetPage { page: 1, delay: Delay::Beats(d) } if (*d - 0.25).abs() < 1e-9)));
        // Lichten: pad 36 krijgt zijn eigen effect én het "alle noten"-effect; paginaknoppen niet.
        let lights36: Vec<usize> = b36.press.iter().filter_map(|a| if let Action::StartLight { clip } = a { Some(*clip) } else { None }).collect();
        assert_eq!(lights36.len(), 2);
        assert!(p.binding(0, 100).is_none());
        assert_eq!(p.lights.iter().find(|l| l.name == "a1").unwrap().events.len(), 2, "noot 12 heeft geen plek");
        // Ontbrekende bestanden staan in het rapport.
        assert!(p.report.missing_files.iter().any(|m| m.contains("missing.wav")));
        assert!(p.report.missing_files.iter().any(|m| m.contains("b1.mid")));
        assert_eq!(p.report.status, Compat::MissingAssets);
        assert!(p.report.devices.iter().any(|d| d.name == "Mystery Device" && d.support == Support::Unknown));
        // Tijdlijnen: uitgeschakelde noot weg, begin op tel 0, gidskleur uit Set Notes.
        let tut = p.timeline(TimelineKind::Tutorial).unwrap();
        assert_eq!(tut.notes.len(), 2);
        assert_eq!(tut.notes[0].beat, 0.0);
        assert_eq!(tut.notes[1].note, 101);
        assert_eq!(tut.guide_color, Some(86));
        assert!(p.timeline(TimelineKind::Performance).is_some());
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        assert_eq!(c.assets.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regressie (Senorita, xenogenesis): een pad zonder klank bestaat wel; hij komt in
    /// `empty_pads`, zodat een druk erop niet als indelingsfout telt.
    #[test]
    fn empty_pads_are_remembered() {
        let s = sample_set();
        // Pagina 2 (index 1): daar geeft het lichtrek alleen noot 36 een effect.
        let at = s.rfind("</Branches></DrumGroupDevice>").unwrap();
        let xml = format!("{}{}{}", &s[..at], drum_branch(40, 0, ""), &s[at..]);
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let dir = std::env::temp_dir();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Song.als").unwrap().project;
        assert!(p.binding(1, 40).is_none());
        assert!(p.empty_pads.contains(&PadRef { page: 1, note: 40 }), "{:?}", p.empty_pads);
        // Pads met een actie zijn niet leeg.
        assert!(p.empty_pads.iter().all(|e| p.binding(e.page, e.note).is_none()));
    }

    /// Regressie (Dash): een Velocity-effect met Out Low = Out Hi = 57 op het tutorialspoor
    /// bepaalt de gidskleur. Met Random of een open bereik blijft het niet ondersteund.
    #[test]
    fn fixed_velocity_on_tutorial_sets_guide_color() {
        let velocity = |lo: u8, hi: u8, mode: u8, random: u8| {
            format!(
                r#"<MidiVelocity><On><Manual Value="true"/></On><Random><Manual Value="{random}"/></Random><Mode><Manual Value="{mode}"/></Mode><Operation><Manual Value="2"/></Operation><MaxOut><Manual Value="{hi}"/></MaxOut><MinOut><Manual Value="{lo}"/></MinOut><Range><Manual Value="127"/></Range><Lowest><Manual Value="1"/></Lowest></MidiVelocity>"#
            )
        };
        let with = |dev: &str| {
            let s = sample_set();
            // Achter Set Notes, als laatste device op het tutorialspoor.
            let at = s[..s.find("Value=\"Setup\"").unwrap()].rfind("</Devices>").unwrap();
            format!("{}{dev}{}", &s[..at], &s[at..])
        };
        let guide = |xml: String| {
            let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
            let dir = std::env::temp_dir();
            let c = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Song.als").unwrap();
            let v = c.project.report.devices.iter().find(|d| d.name.contains("Velocity")).map(|d| d.support);
            (c.project.timeline(TimelineKind::Tutorial).unwrap().guide_color, v)
        };
        assert_eq!(guide(with(&velocity(57, 57, 0, 0))), (Some(57), Some(Support::Native)));
        assert_eq!(guide(with(&velocity(1, 90, 2, 0))), (Some(90), Some(Support::Native)), "Fixed: altijd Out Hi");
        assert_eq!(guide(with(&velocity(57, 57, 0, 10))), (Some(86), Some(Support::Unsupported)), "Random: niet vast");
        assert_eq!(guide(with(&velocity(1, 127, 0, 0))), (Some(86), Some(Support::Unsupported)), "open bereik");
    }

    /// Zet de bestandsverwijzingen van een testset om naar de vorm van Live 10: mappen als
    /// `RelativePathElement`, bestandsnaam los in `Name`, geen `Path`, een misleidende
    /// zoekhint (oude Mac-map) en lichtbestanden in een geneste `FileRef/FileRef`.
    pub(crate) fn live10(xml: &str) -> String {
        let xml = xml
            .replace("<MxDFullFileDrop><FileRef>", r#"<MxDFullFileDrop><Name Value="live.drop[1]"/><FileRef><FileRef>"#)
            .replace("</FileRef></MxDFullFileDrop>", "</FileRef></FileRef></MxDFullFileDrop>")
            .replace("Creator=\"Ableton Live 11.3.43\"", "Creator=\"Ableton Live 10.1.30\"");
        let mut out = String::new();
        let mut rest = xml.as_str();
        while let Some(i) = rest.find("<RelativePath Value=\"") {
            out.push_str(&rest[..i]);
            let after = &rest[i + "<RelativePath Value=\"".len()..];
            let end = after.find("\"/>").unwrap();
            let path = &after[..end];
            let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
            let elems: String = dirs.split('/').filter(|d| !d.is_empty()).enumerate().map(|(i, d)| format!(r#"<RelativePathElement Id="{i}" Dir="{d}"/>"#)).collect();
            out.push_str(&format!(
                r#"<HasRelativePath Value="true"/><RelativePathType Value="3"/><RelativePath>{elems}</RelativePath><Name Value="{name}"/><Type Value="2"/><Data>00</Data><SearchHint><PathHint><RelativePathElement Id="0" Dir="Users"/><RelativePathElement Id="1" Dir="maker"/></PathHint></SearchHint>"#
            ));
            rest = &after[end + 3..];
        }
        out.push_str(rest);
        // Live 10 bewaart geen leesbaar absoluut pad.
        while let Some(i) = out.find("<Path Value=\"") {
            let end = i + out[i..].find("\"/>").unwrap() + 3;
            out.replace_range(i..end, "");
        }
        out
    }

    #[test]
    fn file_ref_reads_live11_and_live10_forms() {
        let parse = |x: &str| Doc::parse(x.as_bytes(), &Limits::default()).unwrap();
        // Live 11/12.
        let d = parse(r#"<FileRef><RelativePath Value="Samples/Kick.wav"/><Path Value="C:/Users/x/Samples/Kick.wav"/></FileRef>"#);
        assert_eq!(file_ref(d.root()), (Some("Samples/Kick.wav".into()), Some("C:/Users/x/Samples/Kick.wav".into())));
        // Live 10: mappen plus naam; de zoekhint (oude Mac-map) telt niet mee.
        let d = parse(
            r#"<FileRef><RelativePath><RelativePathElement Id="1" Dir="Presets"/><RelativePathElement Id="2" Dir="MIDI Effects"/></RelativePath><Name Value="Input Manager v6.0.amxd"/><SearchHint><PathHint><RelativePathElement Id="0" Dir="Users"/></PathHint></SearchHint></FileRef>"#,
        );
        assert_eq!(file_ref(d.root()), (Some("Presets/MIDI Effects/Input Manager v6.0.amxd".into()), None));
        // Live 10, bestand in de projectmap zelf.
        let d = parse(r#"<FileRef><RelativePath /><Name Value="COTB Drums.wav"/></FileRef>"#);
        assert_eq!(file_ref(d.root()).0.as_deref(), Some("COTB Drums.wav"));
        // Live 10, geneste verwijzing van een lichtbestand; de naam van de drop zelf telt niet.
        let d = parse(
            r#"<MxDFullFileDrop><Name Value="live.drop[1]"/><FileRef><FileRef><RelativePath><RelativePathElement Id="22" Dir="Lights"/></RelativePath><Name Value="a1.mid"/></FileRef></FileRef></MxDFullFileDrop>"#,
        );
        assert_eq!(file_ref(d.root()).0.as_deref(), Some("Lights/a1.mid"));
        // Lege map = bovenliggende map; de zoeker blijft binnen de projectmap.
        let d = parse(r#"<FileRef><RelativePath><RelativePathElement Id="1" Dir=""/><RelativePathElement Id="2" Dir="Samples"/></RelativePath><Name Value="x.wav"/></FileRef>"#);
        assert_eq!(file_ref(d.root()).0.as_deref(), Some("../Samples/x.wav"));
        // Leeg lichtvak: geen verwijzing.
        let d = parse(r#"<MxDFullFileDrop><Name Value="live.drop"/><FileRef/></MxDFullFileDrop>"#);
        assert_eq!(file_ref(d.root()), (None, None));
        // Max-device: naam uit beide vormen.
        let mx11 = mx("Resonator v3.0", "", "{}");
        let mx10 = live10(&mx11);
        assert!(mx10.contains("RelativePathElement") && !mx10.contains("<RelativePath Value"));
        assert_eq!(device_name(parse(&mx11).root()), "Resonator v3.0");
        assert_eq!(device_name(parse(&mx10).root()), "Resonator v3.0");
    }

    /// Dezelfde set in Live 10- en Live 11-vorm geeft exact hetzelfde project, ook met een
    /// dubbele bestandsnaam (a.wav in twee mappen) en een bestand dat op naam gevonden wordt.
    #[test]
    fn live10_set_converts_like_live11() {
        let dir = std::env::temp_dir().join(format!("padplay-als10-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Backup/Samples/a.wav", b"RIFF-oud");
        write(&dir, "Samples/Elders/b.wav", b"RIFF");
        write(&dir, "Lights/a1.mid", &midifile::tests::build(&[(0, 0x90, 36, 5), (96, 0x80, 36, 0)]));
        write(&dir, "Lights/all.mid", &midifile::tests::build(&[(10, 0x90, 99, 45)]));
        let new = sample_set();
        let old = live10(&new);
        assert!(!old.contains("<RelativePath Value=") && old.contains("<RelativePathElement"));
        let conv = |xml: &str| {
            let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
            let resolver = Resolver::new(&dir);
            let c = convert(&doc, &resolver, &Limits::default(), "Song.als").unwrap();
            let mut j = serde_json::to_value(&c.project).unwrap();
            j["meta"]["source"] = serde_json::Value::Null;
            (j, c.assets.iter().map(|a| (a.source.clone(), a.dest.clone())).collect::<Vec<_>>())
        };
        let (p11, a11) = conv(&new);
        let (p10, a10) = conv(&old);
        assert_eq!(p10, p11);
        assert_eq!(a10, a11);
        // De juiste a.wav (niet die uit Backup) en de lichtbestanden zijn gevonden.
        assert!(a10.iter().any(|(s, _)| s == &dir.join("Samples").join("a.wav")));
        assert_eq!(p10["lights"].as_array().unwrap().len(), 2);
        assert!(p10["report"]["devices"].as_array().unwrap().iter().any(|d| d["name"] == "MIDI Launcher"));
        assert!(!p10["report"]["devices"].as_array().unwrap().iter().any(|d| d["name"] == "Max-device"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zoals in Carol of the BASS: een Multi Effect vóór een Instrument Rack met twee ketens
    /// (kiezer 0 en 1) en een MultiMIDI met twee gevulde lichtvakken.
    #[test]
    fn multi_effect_and_multimidi_cycle_per_press() {
        let dir = std::env::temp_dir().join(format!("padplay-multi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Samples/b.wav", b"RIFF");
        write(&dir, "Lights/a.mid", &midifile::tests::build(&[(0, 0x90, 36, 5)]));
        write(&dir, "Lights/b.mid", &midifile::tests::build(&[(0, 0x90, 36, 9)]));
        let chain = |sel: u8, file: &str| {
            format!(
                r#"<InstrumentBranch><BranchSelectorRange><Min Value="{sel}"/><Max Value="{sel}"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="0"/><Max Value="127"/></KeyRange></ZoneSettings><DeviceChain><MidiToAudioDeviceChain><Devices>{}</Devices></MidiToAudioDeviceChain></DeviceChain></InstrumentBranch>"#,
                simpler(file, 99)
            )
        };
        let set = |blob: &str| {
            let rack = format!(
                r#"{}<InstrumentGroupDevice><ChainSelector><Manual Value="0"/></ChainSelector><Branches>{}{}</Branches></InstrumentGroupDevice>"#,
                mx("Multi Effect", "", blob),
                chain(1, "Samples/b.wav"),
                chain(0, "Samples/a.wav")
            );
            let drop = |n: u8, file: &str| format!(r#"<MxDFullFileDrop><Name Value="dropfile{n}"/><FileRef><RelativePath Value="{file}"/></FileRef></MxDFullFileDrop>"#);
            mini_set("Samples/a.wav", "Lights/a.mid").replace(&simpler("Samples/a.wav", 959), &rack).replace("Presets/MIDI Launcher.amxd", "Presets/MultiMIDI4.0.amxd").replace(
                r#"<MxDFullFileDrop><FileRef><RelativePath Value="Lights/a.mid"/></FileRef></MxDFullFileDrop>"#,
                &format!(r#"{}<MxDEmptyFileDrop><Name Value="dropfile3"/></MxDEmptyFileDrop>{}"#, drop(2, "Lights/b.mid"), drop(1, "Lights/a.mid")),
            )
        };
        let conv = |xml: &str| {
            let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
            convert(&doc, &Resolver::new(&dir), &Limits::default(), "Multi.als").unwrap().project
        };
        let p = conv(&set(r#"{"Multi Sample Mode":[1],"Release Trigger":[0]}"#));
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let b = p.binding(0, 36).unwrap();
        let cycles: Vec<&Vec<Vec<Action>>> = b.press.iter().filter_map(|a| if let Action::Cycle { variants } = a { Some(variants) } else { None }).collect();
        assert_eq!(cycles.len(), 2, "{:?}", b.press);
        // Geluid: keten 0 (a.wav) eerst, dan keten 1 (b.wav), ongeacht de volgorde in het bestand.
        let file = |v: &Vec<Action>| match v.as_slice() {
            [Action::PlaySample { sample }] => p.samples[*sample].file.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(cycles[0].iter().map(file).collect::<Vec<_>>(), ["assets/Samples/a.wav", "assets/Samples/b.wav"]);
        // Licht: dropfile1 (a) dan dropfile2 (b); het lege vak telt niet mee.
        let light = |v: &Vec<Action>| match v.as_slice() {
            [Action::StartLight { clip }] => p.lights[*clip].name.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(cycles[1].iter().map(light).collect::<Vec<_>>(), ["a", "b"]);
        assert!(p.report.devices.iter().any(|d| d.name.starts_with("Multi Effect") && d.support == Support::Approximated));
        assert!(p.report.devices.iter().any(|d| d.name.starts_with("MultiMIDI") && d.support == Support::Approximated));
        assert!(p.report.devices.iter().all(|d| d.support != Support::Unknown));
        // Andere instellingen: geen wisselen; het rack klinkt zoals opgeslagen (keten 0) en het device is onbekend.
        let p = conv(&set(r#"{"Multi Sample Mode":[0],"Release Trigger":[0]}"#));
        let b = p.binding(0, 36).unwrap();
        let sounds: Vec<&str> = b.press_actions().filter_map(|a| if let Action::PlaySample { sample } = a { Some(p.samples[*sample].file.as_str()) } else { None }).collect();
        assert_eq!(sounds, ["assets/Samples/a.wav"]);
        assert!(p.report.devices.iter().any(|d| d.name.starts_with("Multi Effect") && d.support == Support::Unknown));
        // Zoals in Dash: Multi Effect vóór een MIDI Effect Rack met per keten één lichtbestand.
        let launcher = |file: &str| {
            mx("MIDI Launcher", r#"<MxDIntParameter><Name Value="Skip Silence"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>"#, r#"{"Load MIDI":[0]}"#)
                .replace("<ParameterList>", &format!(r#"<MxDFullFileDrop><FileRef><RelativePath Value="{file}"/></FileRef></MxDFullFileDrop><ParameterList>"#))
        };
        let light_chain = |sel: u8, file: &str| {
            format!(
                r#"<MidiEffectBranch><BranchSelectorRange><Min Value="{sel}"/><Max Value="{sel}"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="0"/><Max Value="127"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                launcher(file)
            )
        };
        let lights = format!(
            r#"{}<MidiEffectGroupDevice><ChainSelector><Manual Value="0"/></ChainSelector><Branches>{}{}</Branches></MidiEffectGroupDevice>"#,
            mx("Multi Effect", "", r#"{"Multi Sample Mode":[1],"Release Trigger":[0]}"#),
            light_chain(1, "Lights/b.mid"),
            light_chain(0, "Lights/a.mid")
        );
        let p = conv(&mini_set("Samples/a.wav", "Lights/a.mid").replace(&launcher("Lights/a.mid"), &lights));
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let b = p.binding(0, 36).unwrap();
        let [Action::PlaySample { .. }, Action::Cycle { variants }] = b.press.as_slice() else { panic!("{:?}", b.press) };
        assert_eq!(variants.iter().map(light).collect::<Vec<_>>(), ["a", "b"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regressie (Carol of the BASS, pagina 6): een genest Instrument Rack waarvan de ketenkiezer
    /// via macro 1 geautomatiseerd is, wordt een `Select` met de lijn in tijdlijntellen.
    #[test]
    fn automated_chain_selector_becomes_select() {
        let dir = std::env::temp_dir().join(format!("padplay-select-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Samples/b.wav", b"RIFF");
        let chain = |sel: u8, file: &str| {
            format!(
                r#"<InstrumentBranch><BranchSelectorRange><Min Value="{sel}"/><Max Value="{sel}"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="0"/><Max Value="127"/></KeyRange></ZoneSettings><DeviceChain><MidiToAudioDeviceChain><Devices>{}</Devices></MidiToAudioDeviceChain></DeviceChain></InstrumentBranch>"#,
                simpler(file, 99)
            )
        };
        let rack = format!(
            r#"<InstrumentGroupDevice><ChainSelector><Manual Value="0"/><AutomationTarget Id="70"/><KeyMidi><Channel Value="16"/><NoteOrController Value="0"/></KeyMidi></ChainSelector><MacroControls.0><Manual Value="0"/><AutomationTarget Id="77"/></MacroControls.0><Branches>{}{}</Branches></InstrumentGroupDevice>"#,
            chain(0, "Samples/a.wav"),
            chain(1, "Samples/b.wav")
        );
        let env = r#"<AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value="77"/></EnvelopeTarget><Automation><Events><FloatEvent Time="-63072000" Value="0"/><FloatEvent Time="10" Value="0"/><FloatEvent Time="10" Value="1"/></Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes>"#;
        // Arrangement begint op tel 4: de lijn schuift mee naar tijdlijntellen.
        let seq = r#"<MainSequencer><ClipTimeable><ArrangerAutomation><Events><MidiClip Time="4"><CurrentStart Value="4"/><CurrentEnd Value="20"/><Loop><LoopStart Value="0"/><LoopEnd Value="16"/><StartRelative Value="0"/><LoopOn Value="false"/></Loop><Notes><KeyTracks><KeyTrack><MidiKey Value="36"/><Notes><MidiNoteEvent Time="0" Duration="0.25" Velocity="127" IsEnabled="true"/></Notes></KeyTrack></KeyTracks></Notes></MidiClip></Events></ArrangerAutomation></ClipTimeable></MainSequencer>"#;
        let set = mini_set("Samples/a.wav", "Lights/none.mid").replace(&simpler("Samples/a.wav", 959), &rack).replacen(
            r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain>"#,
            &format!(r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name>{env}<DeviceChain>{seq}"#),
            1,
        );
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Select.als").unwrap().project;
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let b = p.binding(0, 36).unwrap();
        let Some(Action::Select { automation, values, variants }) = b.press.iter().find(|a| matches!(a, Action::Select { .. })) else { panic!("{:?}", b.press) };
        assert_eq!(values, &[0, 1]);
        let file = |v: &Vec<Action>| match v.as_slice() {
            [Action::PlaySample { sample }] => p.samples[*sample].file.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(variants.iter().map(file).collect::<Vec<_>>(), ["assets/Samples/a.wav", "assets/Samples/b.wav"]);
        let a = &p.automations[*automation];
        assert_eq!((a.initial, a.points.clone()), (0.0, vec![(6.0, 0.0), (6.0, 1.0)]));
        assert_eq!(a.value_at(5.9), 0.0);
        assert_eq!(a.value_at(6.0), 1.0);
        let area = p.report.areas.iter().find(|x| x.name == AREA_AUTOMATION).unwrap();
        assert_eq!(area.level, Level::Full, "{}", area.detail);
        assert!(area.detail.contains("1 ketenkiezer(s) in 1 pads"), "{}", area.detail);
        // Zoals in Carol: een Multi Effect ervoor bedient de kiezer zelf; de lijn is daar een opname
        // van. Dan blijft het wisselen per druk, en de lijn telt als gevolgd.
        let me = mx("Multi Effect", "", r#"{"Multi Sample Mode":[1],"Release Trigger":[0]}"#);
        let doc = Doc::parse(set.replace(&rack, &format!("{me}{rack}")).as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Select.als").unwrap().project;
        let b = p.binding(0, 36).unwrap();
        assert!(b.press.iter().any(|a| matches!(a, Action::Cycle { .. })), "{:?}", b.press);
        assert!(p.automations.is_empty());
        let area = p.report.areas.iter().find(|x| x.name == AREA_AUTOMATION).unwrap();
        assert_eq!(area.level, Level::Full, "{}", area.detail);
        assert!(area.detail.contains("opnames van Multi Effect"), "{}", area.detail);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Depths Selector na een lichtbron zet die lichten in zijn laag (zoals xenogenesis); bypass laat
    /// ze door naar de Depths Mixer (laag 0 van zijn kanaal); een lichtbron ná een Selector krijgt
    /// geen noten meer.
    #[test]
    fn depths_selector_puts_lights_in_a_layer() {
        let dir = std::env::temp_dir().join(format!("padplay-depths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        for (f, c) in [("a", 5), ("b", 9), ("c", 21)] {
            write(&dir, &format!("Lights/{f}.mid"), &midifile::tests::build(&[(0, 0x90, 36, c)]));
        }
        let launcher = |file: &str| {
            mx("MIDI Launcher", r#"<MxDIntParameter><Name Value="Skip Silence"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>"#, r#"{"Load MIDI":[0]}"#)
                .replace("<ParameterList>", &format!(r#"<MxDFullFileDrop><FileRef><RelativePath Value="{file}"/></FileRef></MxDFullFileDrop><ParameterList>"#))
        };
        let sel = |ch: u8, layer: i8, bypass: u8| mx("Depths Selector", "", &format!(r#"{{"live.numbox":[{ch}],"live.numbox[1]":[{layer}],"pictctrl":[{bypass}]}}"#));
        let branch = |devices: String| {
            format!(
                r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="0"/><Max Value="127"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{devices}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let rack = format!(
            r#"<MidiEffectGroupDevice><Branches>{}{}{}</Branches></MidiEffectGroupDevice>{}"#,
            branch(format!("{}{}", launcher("Lights/a.mid"), sel(1, 2, 0))),
            branch(format!("{}{}{}", launcher("Lights/b.mid"), sel(1, -1, 0), launcher("Lights/c.mid"))),
            branch(format!("{}{}", launcher("Lights/c.mid"), sel(3, 0, 1))),
            mx("Depths Mixer", "", r#"{"live.numbox":[1]}"#)
        );
        let set = mini_set("Samples/a.wav", "Lights/a.mid").replace(&launcher("Lights/a.mid"), &rack);
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Depths.als").unwrap().project;
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let b = p.binding(0, 36).unwrap();
        let lights: Vec<(String, Option<Depth>)> =
            b.press.iter().filter_map(|a| if let Action::StartLight { clip } = a { Some((p.lights[*clip].name.clone(), p.lights[*clip].depth)) } else { None }).collect();
        assert_eq!(
            lights,
            [("a".to_string(), Some(Depth { channel: 1, layer: 2 })), ("b".to_string(), Some(Depth { channel: 1, layer: -1 })), ("c".to_string(), Some(Depth { channel: 1, layer: 0 }))],
            "c na de Selector valt weg; c met bypass gaat door naar de Mixer en komt in laag 0"
        );
        assert!(p.report.devices.iter().any(|d| d.name.starts_with("Depths") && d.support == Support::Approximated));
        let area = p.report.areas.iter().find(|a| a.name == AREA_LIGHTS).unwrap();
        assert!(area.detail.starts_with("3 originele lichtbestanden"), "{}", area.detail);
        assert!(area.detail.contains("Depths-lichtlagen nagebootst (3 lagen"), "{}", area.detail);
        assert!(!area.detail.contains("laatste kleur"), "{}", area.detail);
        // De originelen zijn alleen nog als laagkopie in gebruik en gaan eruit.
        assert_eq!(p.lights.len(), 3, "{:?}", p.lights.iter().map(|l| (&l.name, l.depth)).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chain_selector_automation_becomes_page_changes() {
        // Zoals in Bilewater: stapjes op dezelfde tijd, dubbele waarden, beginwaarde vóór tel 0.
        let pts = [(0.0, 0.0), (182.0, 0.0), (182.0, 1.0), (255.5, 1.0), (255.5, 2.0), (472.0, 2.0), (472.0, 2.0), (500.0, 9.0)];
        let (start, ch) = page_changes(Some(0.0), &pts, 7);
        assert_eq!(start, 0);
        assert_eq!(ch, vec![PageChange { beat: 182.0, page: 1 }, PageChange { beat: 255.5, page: 2 }, PageChange { beat: 500.0, page: 6 }]);
    }

    #[test]
    fn looping_clips_repeat() {
        let xml = r#"<T><DeviceChain><MainSequencer><ClipTimeable><ArrangerAutomation><Events>
            <MidiClip Time="8"><CurrentStart Value="8"/><CurrentEnd Value="16"/><Loop><LoopStart Value="0"/><LoopEnd Value="2"/><StartRelative Value="1"/><LoopOn Value="true"/></Loop>
            <Notes><KeyTracks><KeyTrack><MidiKey Value="40"/><Notes><MidiNoteEvent Time="0" Duration="0.5" Velocity="100" IsEnabled="true"/><MidiNoteEvent Time="1.5" Duration="0.5" Velocity="100" IsEnabled="true"/></Notes></KeyTrack></KeyTracks></Notes></MidiClip>
            </Events></ArrangerAutomation></ClipTimeable></MainSequencer></DeviceChain></T>"#;
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let (notes, first) = arrangement_notes(doc.root());
        assert_eq!(first, Some(8.0));
        let beats: Vec<f64> = notes.iter().map(|n| n.beat).collect();
        // Begint op 1 (StartRelative): 1.5 → tel 8.5; daarna elke 2 tellen 0 en 1.5.
        assert_eq!(beats, vec![8.5, 9.0, 10.5, 11.0, 12.5, 13.0, 14.5, 15.0]);
    }

    #[test]
    fn note_masks() {
        assert_eq!(range_mask((0, 127)), u128::MAX);
        assert_eq!(range_mask((0, 0)), 1);
        assert_eq!(range_mask((127, 127)), 1u128 << 127);
        assert_eq!(range_mask((52, 54)).count_ones(), 3);
        assert_eq!(range_mask((60, 50)), 0);
    }

    fn pitch_branch(lo: u8, hi: u8, pitch: i32) -> String {
        format!(
            r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{lo}"/><Max Value="{hi}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices><MidiPitcher><Pitch><Manual Value="{pitch}"/></Pitch></MidiPitcher></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
        )
    }

    #[test]
    fn pass_through_pitch_rack_filters_notes() {
        // Zoals in xenogenesis vóór de Resonator op 52–67: ketens 52–54 en 56–67, dus 55 valt weg.
        let xml = format!("<MidiEffectGroupDevice><Branches>{}{}</Branches></MidiEffectGroupDevice>", pitch_branch(52, 54, 0), pitch_branch(56, 67, 0));
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let pass = note_filter(doc.root()).unwrap();
        let keys = range_mask((52, 67)) & pass;
        assert_eq!(keys.count_ones(), 15);
        assert_eq!((keys >> 55) & 1, 0);
        assert_eq!((keys >> 52) & 1, 1);
        // Een Pitch-device dat transponeert is geen filter.
        let xml = format!("<MidiEffectGroupDevice><Branches>{}</Branches></MidiEffectGroupDevice>", pitch_branch(0, 127, 12));
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        assert_eq!(note_filter(doc.root()), None);
    }
}
