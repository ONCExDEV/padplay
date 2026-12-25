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
use super::clip_audio;
use super::executor::PaletteSequence;
use super::kaskobi::{self, Kind};
use super::layout::note_to_pad;
use super::limits::Limits;
use super::midifile::{self, MidiFile};
use super::model::*;
use super::notefx::{self, Moment, Timed};
use super::resonator;
use super::tempo::{TempoMap, TempoPoint};
use super::xml::{Doc, Node};
use std::collections::{HashMap, HashSet};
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

fn parameter_changes(parameter: Node<'_>, automated: &HashSet<String>) -> bool {
    parameter.child("KeyMidi").is_some() || parameter_automated(parameter, automated)
}

fn parameter_automated(parameter: Node<'_>, automated: &HashSet<String>) -> bool {
    parameter.path("ArrangerAutomation/Events").is_some_and(|events| events.children().any(|e| e.attr("Time").and_then(|t| t.parse::<f64>().ok()).is_some_and(|t| t >= 0.0)))
        || parameter.child("AutomationTarget").and_then(|n| n.attr("Id")).is_some_and(|id| automated.contains(id))
}

fn static_grid_filter(d: Node<'_>, automated: &HashSet<String>) -> Option<(u128, bool)> {
    let mode_changes =
        d.child("ParameterList").is_some_and(|list| list.subtree().any(|p| p.val("Name") == Some(kaskobi::GRID_FILTER_MODE) && p.child("Timeable").is_some_and(|t| parameter_changes(t, automated))));
    if mode_changes || d.child("On").is_some_and(|p| parameter_changes(p, automated)) {
        return None;
    }
    kaskobi::grid_filter(d)
}

/// De deterministische oplopende instelling van het Live Random-effect.
fn alternate_offsets(d: Node<'_>, automated: &HashSet<String>) -> Option<std::ops::Range<i16>> {
    if d.val_bool("Alternate/Manual") != Some(true)
        || d.val_f64("Chance/Manual") != Some(1.0)
        || d.val_f64("Scale/Manual") != Some(1.0)
        || d.val_i64("Sign/Manual") != Some(0)
        || d.find("UseCurrentScale").is_some()
        || ["Alternate", "Chance", "Choices", "Scale", "Sign"].iter().any(|name| d.child(name).is_some_and(|p| parameter_changes(p, automated)))
    {
        return None;
    }
    let choices = d.val_i64("Choices/Manual").filter(|n| (2..=24).contains(n))?;
    Some(0..choices as i16)
}

fn append_variants(press: &mut Vec<Action>, variants: Vec<Vec<Action>>) -> bool {
    if variants.iter().flatten().any(|a| matches!(a, Action::Cycle { .. } | Action::Select { .. })) {
        return false;
    }
    if variants.iter().all(|v| *v == variants[0]) {
        press.extend(variants.into_iter().next().unwrap_or_default());
    } else {
        press.push(Action::Cycle { variants });
    }
    true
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
    // Oudere Live-versies: Panorama, StereoSeparation en Source (1 = stereo).
    f("Balance/Manual", 0.0)
        && f("Panorama/Manual", 0.0)
        && f("StereoSeparation/Manual", 1.0)
        && d.val_i64("Source/Manual").is_none_or(|m| m == 1)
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

/// Ableton's Reverb lezen. `None` bij Freeze (een bevroren galm is geen vaste klank).
fn reverb_device(d: Node<'_>) -> Option<ReverbParams> {
    if d.val_bool("FreezeOn/Manual") == Some(true) {
        return None;
    }
    let f = |k: &str, def: f64| d.val_f64(&format!("{k}/Manual")).unwrap_or(def);
    let on = |k: &str| d.val_bool(&format!("{k}/Manual")) == Some(true);
    // Invoerfilter: een band rond BandFreq met BandWidth octaven; Lo/Hi Cut zetten elke kant aan.
    let (freq, width) = (f("BandFreq", 830.0).clamp(20.0, 18_000.0) as f32, f("BandWidth", 5.85).clamp(0.5, 9.0) as f32);
    let half = 2f32.powf(width / 2.0);
    Some(ReverbParams {
        predelay_ms: f("PreDelay", 2.5).clamp(0.0, 250.0) as f32,
        decay_ms: f("DecayTime", 1200.0).clamp(200.0, 60_000.0) as f32,
        size: f("RoomSize", 100.0).clamp(0.22, 500.0) as f32,
        wet: f("MixDirect", 0.5).clamp(0.0, 1.0) as f32,
        in_lowcut: on("BandLowOn").then_some(freq / half),
        in_hicut: on("BandHighOn").then_some(freq * half),
        hi_shelf: on("ShelfHighOn").then(|| (f("ShelfHiFreq", 4500.0) as f32, f("ShelfHiGain", 0.7) as f32)),
        width: (f("StereoSeparation", 100.0) / 100.0).clamp(0.0, 1.0) as f32,
    })
}

/// Sync-keuzes van Delay en Simple Delay in zestienden; de set bewaart de index (de preset
/// "Dotted Eighth Note" staat op 2 = 3 zestienden).
const DELAY_SIXTEENTHS: [f64; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 16.0];

/// Ableton's Delay (Live 10+, tag `Delay`) of Simple Delay (tag `CrossDelay`) lezen, met de tijden
/// in ms bij `bpm`. `None` bij Freeze of automatisering van een parameter. Modulatie wordt
/// genegeerd.
fn delay_device(d: Node<'_>, bpm: f64, automated: &HashSet<String>) -> Option<DelayParams> {
    if d.children().any(|p| parameter_changes(p, automated)) {
        return None;
    }
    let f = |k: &str| d.val_f64(&format!("{k}/Manual"));
    let on = |k: &str| d.val_bool(&format!("{k}/Manual")) == Some(true);
    let sixteenth_ms = 60_000.0 / bpm.clamp(20.0, 999.0) / 4.0;
    let synced = |index: Option<f64>, offset: Option<f64>| {
        let n = DELAY_SIXTEENTHS[index.unwrap_or(2.0).round().clamp(0.0, 7.0) as usize];
        // Offset (swing) ±33 %: als fractie of als procent bewaard.
        let o = offset.unwrap_or(0.0);
        let o = if o.abs() > 1.0 { o / 100.0 } else { o };
        n * sixteenth_ms * (1.0 + o.clamp(-0.5, 0.5))
    };
    let (l, r, ping_pong, filter) = match d.tag() {
        "Delay" => {
            if on("Freeze") {
                return None;
            }
            // Vrije tijd in seconden (DelayLine_TimeL 0,0221 = 22,1 ms in dezelfde set).
            let side = |s: &str| {
                if on(&format!("DelayLine_Sync{s}")) {
                    synced(f(&format!("DelayLine_SyncedSixteenth{s}")), f(&format!("DelayLine_Offset{s}")))
                } else {
                    f(&format!("DelayLine_Time{s}")).unwrap_or(0.1) * 1000.0
                }
            };
            let l = side("L");
            let r = if on("DelayLine_Link") { l } else { side("R") };
            let filter = on("Filter_On").then(|| {
                let freq = f("Filter_Frequency").unwrap_or(1000.0).clamp(20.0, 20_000.0);
                let half = 2f64.powf(f("Filter_Bandwidth").unwrap_or(8.0).clamp(0.5, 9.0) / 2.0);
                ((freq / half) as f32, (freq * half) as f32)
            });
            (l, r, on("DelayLine_PingPong"), filter)
        }
        "CrossDelay" => {
            let side = |s: &str| if on(&format!("SyncMode{s}")) { synced(f(&format!("BeatDelayEnum{}", &s[..1])), f(&format!("NoteOffset{s}"))) } else { f(&format!("MsDelay{s}")).unwrap_or(100.0) };
            let l = side("Left");
            let r = if on("Linked") { l } else { side("Right") };
            (l, r, false, None)
        }
        _ => return None,
    };
    Some(DelayParams {
        time_ms: [l.clamp(1.0, 5000.0) as f32, r.clamp(1.0, 5000.0) as f32],
        feedback: f("Feedback").unwrap_or(0.5).clamp(0.0, 0.95) as f32,
        wet: f("DryWet").unwrap_or(0.5).clamp(0.0, 1.0) as f32,
        ping_pong,
        filter,
    })
}

/// Ableton's Saturator, eenvoudig: Drive (`PreDrive`, dB), Output (`PostDrive`, dB), Dry/Wet en
/// het type. Zachte krommen (Analog Clip, Soft Sine, Medium en Hard Curve) worden één tanh-kromme,
/// Digital Clip een harde grens. `None` bij Sinoid Fold, Waveshaper, automatisering of als de
/// Drive-parameter ontbreekt (dan is de opbouw van het device onbekend).
fn saturator_device(d: Node<'_>, automated: &HashSet<String>) -> Option<SaturatorParams> {
    if d.children().any(|p| parameter_changes(p, automated)) {
        return None;
    }
    let drive = d.val_f64("PreDrive/Manual")?;
    let hard = match d.val_f64("Type/Manual").unwrap_or(0.0).round() as i64 {
        0..=3 => false,
        5 => true,
        _ => return None,
    };
    Some(SaturatorParams {
        drive_db: drive.clamp(-36.0, 36.0) as f32,
        hard,
        output_db: d.val_f64("PostDrive/Manual").unwrap_or(0.0).clamp(-36.0, 36.0) as f32,
        wet: d.val_f64("DryWet/Manual").unwrap_or(1.0).clamp(0.0, 1.0) as f32,
    })
}

/// De fader van een spoor (lineair).
fn fader(t: Node<'_>) -> f32 {
    t.val_f64("DeviceChain/Mixer/Volume/Manual").unwrap_or(1.0).clamp(0.0, 4.0) as f32
}

/// Totale lineaire versterking van een spoor na het optellen (Utility, Limiter-Gain, fader).
fn chain_gain(t: Node<'_>, automated: &HashSet<String>) -> f32 {
    bus_chain(&[t], automated).0.iter().map(|s| s.gain).product()
}

/// Een returnspoor: de keten die PadPlay vooraf in een klank kan rekenen, volume, panorama en of
/// het klinkt.
#[derive(Clone, Debug, Default)]
struct ReturnBus {
    chain: Vec<SoundFx>,
    /// Devices in die keten (index, tag); ze tellen als verwerkt zodra een send de return gebruikt.
    compiled: Vec<(u32, &'static str)>,
    volume: f32,
    pan: f32,
    audible: bool,
}

/// De lineaire audio-effecten van een keten (EQ Eight, vaste Auto Filter, Reverb, Delay, Utility-
/// volume) als [`SoundFx`], in volgorde, met de devices die erin zitten. Wat niet lineair of niet
/// vast is (automatisering, Freeze, racks, dynamiek), blijft eruit en wordt apart gemeld.
fn linear_chain(devs: Node<'_>, bpm: f64, automated: &HashSet<String>) -> (Vec<SoundFx>, Vec<(u32, &'static str)>) {
    let mut fx = Vec::new();
    let mut used = Vec::new();
    for d in devs.children().filter(|d| is_on(*d)) {
        let i = d.document_index();
        match d.tag() {
            "Eq8" => {
                if let Some(e) = eq_device(d) {
                    if !e.is_neutral() {
                        fx.push(SoundFx::Eq(e));
                    }
                    used.push((i, "Eq8"));
                }
            }
            "AutoFilter" => {
                if let Some(e) = auto_filter_eq(d, automated) {
                    fx.push(SoundFx::Eq(e));
                    used.push((i, "AutoFilter"));
                }
            }
            "Reverb" if !d.children().any(|p| parameter_changes(p, automated)) => {
                if let Some(p) = reverb_device(d) {
                    fx.push(SoundFx::Reverb(p));
                    used.push((i, "Reverb"));
                }
            }
            "Delay" | "CrossDelay" => {
                if let Some(p) = delay_device(d, bpm, automated) {
                    fx.push(SoundFx::Delay(p));
                    used.push((i, "Delay"));
                }
            }
            "StereoGain" if !d.children().any(|p| parameter_changes(p, automated)) => {
                let g = if d.val_bool("Mute/Manual") == Some(true) { 0.0 } else { d.val_f64("Gain/Manual").unwrap_or(1.0).clamp(0.0, 8.0) as f32 };
                if (g - 1.0).abs() > 1e-6 {
                    fx.push(SoundFx::Gain(g));
                }
                used.push((i, "StereoGain"));
            }
            _ => {}
        }
    }
    (fx, used)
}

/// Alle returnsporen in de volgorde van de sends.
fn return_buses(tracks: &[Node<'_>], bpm: f64, automated: &HashSet<String>) -> Vec<ReturnBus> {
    tracks
        .iter()
        .filter(|t| t.tag() == "ReturnTrack")
        .map(|r| {
            let (chain, compiled) = track_devices(*r).map(|d| linear_chain(d, bpm, automated)).unwrap_or_default();
            ReturnBus {
                chain,
                compiled,
                volume: fader(*r),
                pan: r.val_f64("DeviceChain/Mixer/Pan/Manual").unwrap_or(0.0).clamp(-1.0, 1.0) as f32,
                audible: r.val_bool("DeviceChain/Mixer/Speaker/Manual") != Some(false),
            }
        })
        .collect()
}

/// De hoorbare sends van een spoor: (return, niveau lineair). Onder −60 dB telt niet (Ableton's
/// laagste stand is −70 dB, "−inf").
fn audible_sends(t: Node<'_>) -> Vec<(usize, f32)> {
    t.path("DeviceChain/Mixer/Sends")
        .map(|s| {
            s.children().enumerate().filter(|(_, h)| h.val_bool("Active") != Some(false)).filter_map(|(i, h)| h.val_f64("Send/Manual").map(|v| (i, v as f32))).filter(|(_, v)| *v >= 0.001).collect()
        })
        .unwrap_or_default()
}

/// De groepen rond een spoor, binnenste eerst.
fn groups_of<'a>(track: Node<'a>, tracks: &[Node<'a>]) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    let mut id = track.val_i64("TrackGroupId").unwrap_or(-1);
    while id >= 0 && out.len() < 16 {
        let Some(g) = tracks.iter().copied().find(|x| x.tag() == "GroupTrack" && x.attr("Id").and_then(|v| v.parse::<i64>().ok()) == Some(id)) else { break };
        out.push(g);
        id = g.val_i64("TrackGroupId").unwrap_or(-1);
    }
    out
}

/// `before`, dan de rest van de route; met sends wordt dat een splitsing: de droge tak (de rest)
/// plus een tak per send.
fn with_sends(mut before: Vec<SoundFx>, rest: Vec<SoundFx>, sends: Vec<Branch>) -> Vec<SoundFx> {
    if sends.is_empty() {
        before.extend(rest);
    } else {
        let mut branches = vec![Branch { level: 1.0, pan: 0.0, chain: rest }];
        branches.extend(sends);
        before.push(SoundFx::Split(branches));
    }
    before
}

/// Audio-effecten van Ableton die op een returnspoor als deel van de return-keten gelden.
const AUDIO_FX_TAGS: &[&str] = &[
    "Reverb",
    "Delay",
    "CrossDelay",
    "PingPongDelay",
    "FilterDelay",
    "Echo",
    "Eq8",
    "AutoFilter",
    "StereoGain",
    "Saturator",
    "Compressor2",
    "GlueCompressor",
    "Limiter",
    "Chorus2",
    "PhaserNew",
    "AutoPan",
    "Redux2",
    "Overdrive",
    "Gate",
    "MultibandDynamics",
];

/// Een vaste Auto Filter (geen LFO, envelop, drive of automatisering; Clean-circuit; laag- of
/// hoogdoorlaat) als EQ-banden: 12 dB = één tweede-ordestap, 24 dB = twee (Butterworth). De
/// frequentieknop staat in Ableton als nootwaarde (69 = 440 Hz). Resonantie > 0 wordt benaderd.
fn auto_filter_eq(d: Node<'_>, automated: &HashSet<String>) -> Option<EqDevice> {
    let f = |k: &str| d.val_f64(&format!("{k}/Manual"));
    if [f("LfoAmount"), f("ModHub"), f("Drive")].iter().any(|v| v.unwrap_or(0.0).abs() > 1e-6) || f("CircuitLpHp").unwrap_or(0.0) != 0.0 {
        return None;
    }
    if ["Cutoff", "FilterType", "Resonance", "On", "LfoAmount", "ModHub"].iter().any(|p| d.child(p).is_some_and(|n| parameter_changes(n, automated))) {
        return None;
    }
    let low = match f("FilterType").unwrap_or(0.0) as i64 {
        0 => true,
        1 => false,
        _ => return None,
    };
    let freq = (440.0 * 2f64.powf((f("Cutoff").unwrap_or(135.0).clamp(20.0, 135.0) - 69.0) / 12.0)) as f32;
    let res = f("Resonance").unwrap_or(0.0).clamp(0.0, 1.25) as f32;
    let mode = if low { 6 } else { 1 };
    let steep = d.val_bool("Slope/Manual").unwrap_or(true);
    let qs: &[f32] = if steep { &[0.5412, 1.3066] } else { &[std::f32::consts::FRAC_1_SQRT_2] };
    let n = qs.len();
    let bands = qs.iter().enumerate().map(|(i, q)| EqBand { mode, freq, gain_db: 0.0, q: if i + 1 == n { q * (1.0 + 4.0 * res) } else { *q } }).collect();
    Some(EqDevice { bands, scale: 1.0, out_db: 0.0 })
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

/// Ableton's Compressor in de Peak-stand, zonder automatisering of externe sidechain-bron.
/// Drempel staat lineair in de set (1 = 0 dB), attack en release in ms, knie in dB.
fn compressor(d: Node<'_>, automated: &HashSet<String>) -> Option<CompressorParams> {
    if d.val_i64("Model/Manual").unwrap_or(0) != 0 || d.children().any(|p| parameter_automated(p, automated)) {
        return None;
    }
    // Een sidechain met een echte bron (ander spoor) kan PadPlay niet volgen.
    let side = d.path("SideChain");
    if side.is_some_and(|s| s.val_bool("OnOff/Manual") == Some(true) && s.val("RoutedInput/Routable/Target").is_some_and(|t| !t.ends_with("/None"))) {
        return None;
    }
    let threshold = d.val_f64("Threshold/Manual")?;
    if threshold <= 0.0 {
        return None;
    }
    let mut p = CompressorParams {
        threshold_db: (20.0 * threshold.log10()) as f32,
        ratio: d.val_f64("Ratio/Manual").unwrap_or(4.0).clamp(1.0, 1000.0) as f32,
        attack_ms: d.val_f64("Attack/Manual").unwrap_or(2.0).clamp(0.01, 1000.0) as f32,
        release_ms: d.val_f64("Release/Manual").unwrap_or(50.0).clamp(1.0, 3000.0) as f32,
        knee_db: d.val_f64("Knee/Manual").unwrap_or(6.0).clamp(0.0, 18.0) as f32,
        makeup_db: d.val_f64("Gain/Manual").unwrap_or(0.0).clamp(-36.0, 36.0) as f32,
        dry_wet: d.val_f64("DryWet/Manual").unwrap_or(1.0).clamp(0.0, 1.0) as f32,
    };
    if d.val_bool("GainCompensation/Manual") == Some(true) {
        p.makeup_db += p.auto_makeup_db();
    }
    Some(p)
}

/// De keten na het optellen: devices (Compressor, Limiter, Utility) en fader van het audiospoor,
/// dan van de groepen waar het in zit, dan van de master. Lineaire versterking tussen twee
/// stappen wordt samengevoegd in de volgende stap.
fn bus_chain(chain: &[Node<'_>], automated: &HashSet<String>) -> (Vec<BusStage>, usize, Vec<u32>) {
    let mut stages = Vec::new();
    let mut pending = 1.0f32;
    let mut limiters = 0;
    let mut compressors = Vec::new();
    for t in chain {
        if let Some(devs) = track_devices(*t).or_else(|| t.path("DeviceChain/Devices")) {
            for d in devs.children().filter(|d| is_on(*d)) {
                match d.tag() {
                    "Compressor2" => {
                        if let Some(p) = compressor(d, automated) {
                            stages.push(BusStage { gain: pending, limiter: None, compressor: Some(p) });
                            pending = 1.0;
                            compressors.push(d.document_index());
                        }
                    }
                    "Limiter" => {
                        let (g, p) = limiter(d);
                        stages.push(BusStage { gain: pending * g, limiter: Some(p), compressor: None });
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
        stages.push(BusStage { gain: pending, limiter: None, compressor: None });
    }
    (stages, limiters, compressors)
}

/// De devices van een rack-keten.
fn branch_devices<'a>(branch: Node<'a>) -> Option<Node<'a>> {
    branch.child("DeviceChain")?.children().find_map(|c| c.child("Devices"))
}

fn track_devices<'a>(track: Node<'a>) -> Option<Node<'a>> {
    track.path("DeviceChain/DeviceChain/Devices")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutomationKind {
    /// Wordt niet gevolgd.
    Other,
    /// Stuurt iets dat PadPlay niet nodig heeft (bijv. de Video Palette-trigger van Project Control).
    NotNeeded,
    /// Kiest tussen ketens met alleen Tempo Changers; het tempo zelf volgt uit de mastertempo-lijn.
    ViaTempo,
}

/// Wat een automatiseringslijn (via haar doel-id) bestuurt.
/// Leesbare naam van een automatiseringsdoel: "parameter van device (plek)".
fn automation_label(root: Node<'_>, id: &str) -> String {
    let Some(param) = root.descendants("AutomationTarget").find(|n| n.attr("Id") == Some(id)).and_then(|n| n.parent()) else {
        return format!("doel {id} (niet gevonden)");
    };
    // Max-parameter: de naam staat in het element boven `Timeable`.
    let name = match param.tag() {
        "Timeable" => param.parent().and_then(|mx| mx.val("Name")).unwrap_or("Max-parameter").to_string(),
        tag => tag.to_string(),
    };
    let mut up = param.parent();
    while let Some(n) = up {
        let tag = n.tag();
        if tag.ends_with("Device") || tag.starts_with("MxDevice") || tag == "Mixer" || tag.ends_with("Track") {
            let owner = if tag.ends_with("Track") { "spoor".to_string() } else { device_name(n) };
            let at = if tag.ends_with("Track") { format!("\"{}\"", name_of(n)) } else { place(n) };
            return format!("{name} van {owner} ({at})");
        }
        up = n.parent();
    }
    name
}

fn automation_kind(root: Node<'_>, id: &str, has_tempo_map: bool) -> AutomationKind {
    let Some(param) = root.descendants("AutomationTarget").find(|n| n.attr("Id") == Some(id)).and_then(|n| n.parent()) else {
        return AutomationKind::Other;
    };
    // Max-parameter: <MxDIntParameter><Name/><Timeable><AutomationTarget/></Timeable>.
    if param.tag() == "Timeable"
        && let Some(mx) = param.parent()
        && let Some(name) = mx.val("Name")
    {
        let mut up = mx.parent();
        while let Some(n) = up {
            if n.tag().starts_with("MxDevice") {
                if device_name(n).starts_with("Project Control") && !kaskobi::project_control_action_parameter(name) {
                    return AutomationKind::NotNeeded;
                }
                break;
            }
            up = n.parent();
        }
        return AutomationKind::Other;
    }
    if has_tempo_map
        && param.tag().starts_with("MacroControls")
        && let Some(rack) = param.parent().filter(|r| r.tag().ends_with("GroupDevice"))
    {
        let mut devices = branches(rack).filter_map(branch_devices).flat_map(|d| d.children()).peekable();
        if devices.peek().is_some() && devices.all(|d| d.tag().starts_with("MxDevice") && device_name(d).starts_with("Tempo Changer")) {
            return AutomationKind::ViaTempo;
        }
    }
    AutomationKind::Other
}

const INACTIVE_NOTE: &str = "staat in een lichtketen die uit staat of die de vaste ketenkiezer niet kiest; doet in Ableton niets";

/// Waar een device in het project staat, voor het rapport: "spoor › rack › keten (toetsen) › …".
fn place(d: Node<'_>) -> String {
    let mut parts = Vec::new();
    // Toetsen die dit device kunnen bereiken: de doorsnede van alle omringende ketens.
    let (mut low, mut high) = (0u8, 127u8);
    let mut node = d.parent();
    while let Some(n) = node {
        let tag = n.tag();
        let named = |n: Node<'_>| n.val("Name/EffectiveName").or_else(|| n.val("Name")).or_else(|| n.val("UserName")).filter(|s| !s.trim().is_empty()).map(str::to_string);
        if tag.ends_with("Track") && tag != "MasterTrack" {
            parts.push(format!("spoor \"{}\"", named(n).unwrap_or_else(|| "?".into())));
            break;
        } else if tag.ends_with("GroupDevice") {
            let label = device_name(n);
            parts.push(match n.val("UserName").filter(|s| !s.trim().is_empty()) {
                Some(user) => format!("{label} \"{user}\""),
                None => label,
            });
        } else if tag.ends_with("Branch") {
            let mut label = named(n).map(|s| format!("keten \"{s}\"")).unwrap_or_else(|| "keten".into());
            if let Some(rn) = n.val_i64("BranchInfo/ReceivingNote") {
                label.push_str(&format!(" (pad noot {})", 128 - rn));
                if let Ok(note) = u8::try_from(128 - rn) {
                    (low, high) = (low.max(note), high.min(note));
                }
            } else {
                let (lo, hi) = key_range(n);
                (low, high) = (low.max(lo), high.min(hi));
                if (lo, hi) != (0, 127) {
                    label.push_str(&if lo == hi { format!(" (toets {lo})") } else { format!(" (toetsen {lo}–{hi})") });
                }
                if let Some((s, e)) = selector(n).filter(|&r| r != (0, 127)) {
                    label.push_str(&if s == e { format!(" [kiezer {s}]") } else { format!(" [kiezer {s}–{e}]") });
                }
            }
            parts.push(label);
        }
        node = n.parent();
    }
    parts.reverse();
    let mut out = parts.join(" › ");
    out.push_str(&pads_label(low, high));
    out
}

/// Welke Launchpad-knoppen een toetszone raakt, voor het rapport ("niets stil weglaten").
fn pads_label(low: u8, high: u8) -> String {
    if low > high {
        return " → geen knop (toetszones sluiten elkaar uit)".into();
    }
    if (low, high) == (0, 127) {
        return " → alle knoppen".into();
    }
    let pads = (low..=high).filter(|&n| note_to_pad(n).is_some()).count();
    match pads {
        0 => format!(" → geen knop op de Launchpad (noot {low}–{high})"),
        _ if low == high => format!(" → knop {low}"),
        n => format!(" → {n} knop(pen), noot {low}–{high}"),
    }
}

/// [`place`] van een device via zijn documentindex.
fn place_of(any: Node<'_>, index: u32) -> String {
    any.sibling_at(index).map(place).unwrap_or_default()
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

fn is_tutorial(track: Node<'_>) -> bool {
    name_of(track).to_ascii_lowercase().contains("tutorial")
}

fn has_light_source(devices: Node<'_>) -> bool {
    devices.children().filter(|d| is_on(*d)).any(|d| {
        let generates_light = d.tag().starts_with("MxDevice")
            && matches!(kaskobi::identify(&device_name(d)).kind, Kind::MidiLauncher | Kind::MidiFire | Kind::Lightweight | Kind::MultiMidi | Kind::MultiLight3 | Kind::Resonator | Kind::Iris);
        generates_light || branches(d).filter(|b| branch_audible(*b)).any(|b| branch_devices(b).is_some_and(has_light_source))
    })
}

/// Een spoor dat zijn MIDI rechtstreeks naar een Launchpad stuurt en daarvoor alleen Ableton's
/// eigen MIDI-effecten gebruikt (Chord, Pitch, Arpeggiator, Velocity, Note Length in racks), zonder
/// instrument: een klassiek lichtspoor zonder Max-devices (bv. "Lights" in oudere covers).
fn note_light_track(track: Node<'_>, devices: Node<'_>) -> bool {
    let to_launchpad = midi_route(track, "DeviceChain/MidiOutputRouting/Target").is_some_and(|r| r.starts_with("MidiOut/External") && r.to_ascii_lowercase().contains("launchpad"));
    if !to_launchpad {
        return false;
    }
    let (mut effects, mut instruments) = (0usize, 0usize);
    walk(devices, &mut |d| {
        if !is_on(d) {
            return;
        }
        instruments += usize::from(is_instrument(d));
        effects += usize::from(matches!(d.tag(), "MidiEffectGroupDevice" | "MidiChord" | "MidiPitcher" | "MidiArpeggiator" | "MidiVelocity" | "MidiNoteLength" | "MidiScale" | "MidiRandom"));
    });
    effects > 0 && instruments == 0
}

/// Alleen concrete poorten en interne trackbestemmingen kunnen een gedeelde route bewijzen.
fn midi_route<'a>(track: Node<'a>, path: &str) -> Option<&'a str> {
    track.val(path).filter(|route| !route.is_empty() && !route.ends_with("/None"))
}

fn light_tracks<'a>(tracks: &[Node<'a>], audio: Option<Node<'a>>) -> Vec<(Node<'a>, Node<'a>)> {
    let candidates: Vec<_> = tracks
        .iter()
        .copied()
        .filter(|&t| t.tag() == "MidiTrack" && Some(t) != audio && !is_tutorial(t) && t.val_bool("DeviceChain/Mixer/Speaker/Manual").unwrap_or(true))
        .filter_map(|t| track_devices(t).map(|d| (t, d)))
        .collect();
    let primary = candidates
        .iter()
        .copied()
        .find(|&(t, _)| name_of(t).eq_ignore_ascii_case("Lights Channel"))
        .or_else(|| candidates.iter().copied().find(|&(_, d)| has_light_source(d)))
        .or_else(|| candidates.iter().copied().find(|&(t, d)| note_light_track(t, d)));
    let Some((track, devices)) = primary else { return Vec::new() };
    let input = "DeviceChain/MidiInputRouting/Target";
    let output = "DeviceChain/MidiOutputRouting/Target";
    let mut selected = vec![(track, devices)];
    if let (Some(source), Some(destination)) = (midi_route(track, input), midi_route(track, output)) {
        selected.extend(candidates.into_iter().filter(|&(t, d)| t != track && midi_route(t, input) == Some(source) && midi_route(t, output) == Some(destination) && has_light_source(d)));
    }
    selected
}

/// Lichtsporen die niet meedoen omdat ze naar een ander extern apparaat sturen dan de gekozen
/// lichtsporen (projecten voor meerdere Launchpads). Geeft (spoor, uitgangspoort).
fn other_controller_tracks<'a>(tracks: &[Node<'a>], audio: Option<Node<'a>>) -> Vec<(Node<'a>, String)> {
    let output = "DeviceChain/MidiOutputRouting/Target";
    let selected = light_tracks(tracks, audio);
    let Some(main) = selected.first().and_then(|(t, _)| midi_route(*t, output)) else { return Vec::new() };
    let device = |route: &str| route.rsplit_once('/').map_or(route, |(d, _)| d).to_string();
    let main = device(main);
    if !main.starts_with("MidiOut/External") {
        return Vec::new();
    }
    tracks
        .iter()
        .copied()
        .filter(|t| t.tag() == "MidiTrack" && !selected.iter().any(|(s, _)| s == t))
        .filter(|t| track_devices(*t).is_some_and(has_light_source))
        .filter_map(|t| {
            let route = midi_route(t, output)?;
            let port = device(route);
            (port.starts_with("MidiOut/External") && port != main).then(|| (t, port.trim_start_matches("MidiOut/External.Dev:").to_string()))
        })
        .collect()
}

/// Instrumenten die van MIDI klank maken (Ableton's eigen instrumenten, Max-instrumenten, plug-ins).
fn is_instrument(d: Node<'_>) -> bool {
    let tag = d.tag();
    matches!(
        tag,
        "InstrumentGroupDevice"
            | "DrumGroupDevice"
            | "OriginalSimpler"
            | "MultiSampler"
            | "InstrumentImpulse"
            | "Operator"
            | "UltraAnalog"
            | "InstrumentVector"
            | "LoungeLizard"
            | "StringStudio"
            | "Collision"
            | "Drift"
            | "InstrumentMeld"
            | "Tension"
    ) || tag.starts_with("MxDeviceInstrument")
        || tag.ends_with("PluginDevice")
}

/// MIDI-sporen die PadPlay niet gebruikt, met hun routering en inhoud, zodat niets stil wegvalt:
/// "spoor "X": MIDI van … naar …; 2 instrument(en), 3 lichtdevice(s), …".
fn unfollowed_tracks(tracks: &[Node<'_>], followed: &[Node<'_>]) -> Vec<String> {
    let mut out = Vec::new();
    for &t in tracks.iter().filter(|t| t.tag() == "MidiTrack" && !followed.contains(t)) {
        let (mut devices, mut instruments, mut lights) = (0usize, 0usize, 0usize);
        if let Some(devs) = track_devices(t) {
            walk(devs, &mut |d| {
                if !is_on(d) {
                    return;
                }
                devices += usize::from(!d.tag().ends_with("GroupDevice") || is_instrument(d));
                instruments += usize::from(is_instrument(d) && !d.tag().ends_with("GroupDevice"));
                lights += usize::from(
                    d.tag().starts_with("MxDevice")
                        && matches!(
                            kaskobi::identify(&device_name(d)).kind,
                            Kind::MidiLauncher | Kind::MidiFire | Kind::Lightweight | Kind::MultiMidi | Kind::MultiLight3 | Kind::Resonator | Kind::Iris
                        ),
                );
            });
        }
        let arranged =
            t.path("DeviceChain/MainSequencer/ClipTimeable/ArrangerAutomation/Events").map_or(0, |e| e.children().filter(|c| c.tag() == "MidiClip" && c.val_bool("Disabled") != Some(true)).count());
        let session = t.path("DeviceChain/MainSequencer/ClipSlotList").map_or(0, |l| l.descendants("MidiClip").count());
        // Alleen sporen met iets dat klank of licht kan maken. Losse MIDI-effecten en Max-devices
        // (Project Control, MIDI Manager …) staan al per device in het rapport.
        if instruments == 0 && lights == 0 && arranged == 0 && session == 0 {
            continue;
        }
        let route = |path: &str| {
            midi_route(t, path).map_or_else(
                || "geen".to_string(),
                |r| r.trim_start_matches("MidiIn/").trim_start_matches("MidiOut/").trim_start_matches("External.Dev:").trim_start_matches("External.All/").to_string(),
            )
        };
        let mut content = Vec::new();
        if instruments > 0 {
            content.push(format!("{instruments} instrument(en)"));
        }
        if lights > 0 {
            content.push(format!("{lights} lichtdevice(s)"));
        }
        if devices > instruments + lights {
            content.push(format!("{} ander(e) device(s)", devices - instruments - lights));
        }
        if arranged > 0 {
            content.push(format!("{arranged} MIDI-clip(s) in het arrangement"));
        }
        if session > 0 {
            content.push(format!("{session} sessieclip(s)"));
        }
        let off = if t.val_bool("DeviceChain/Mixer/Speaker/Manual") == Some(false) { ", staat uit" } else { "" };
        out.push(format!("spoor \"{}\"{off}: MIDI van {} naar {}; {}", name_of(t), route("DeviceChain/MidiInputRouting/Target"), route("DeviceChain/MidiOutputRouting/Target"), content.join(", ")));
    }
    out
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
fn is_top_lights(name: &str) -> bool {
    name.to_ascii_lowercase().replace([' ', '_', '-'], "").starts_with("toplights")
}

fn velocity_range(branch: Node<'_>) -> (u8, u8) {
    let lo = branch.val_i64("ZoneSettings/VelocityRange/Min").unwrap_or(1).clamp(0, 127) as u8;
    let hi = branch.val_i64("ZoneSettings/VelocityRange/Max").unwrap_or(127).clamp(0, 127) as u8;
    (lo, hi.max(lo))
}

fn range_mask((lo, hi): (u8, u8)) -> u128 {
    let hi = hi.min(127);
    if lo > hi {
        return 0;
    }
    let upto = |n: u8| if n >= 127 { u128::MAX } else { (1u128 << (n + 1)) - 1 };
    upto(hi) & !(if lo == 0 { 0 } else { upto(lo - 1) })
}

/// Fysieke triggernoten blijven de sleutels van de padbindings. Per knop staan de MIDI-noten
/// die er nu door de keten gaan, met aanslag en timing: een effect kan de toonhoogte, de
/// aanslag of de lengte hebben veranderd. De toonhoogte bepaalt welke toetszones en
/// lichtdevices signaal krijgen.
#[derive(Clone)]
struct NoteRoute {
    notes: Vec<Vec<Timed>>,
}

fn add_note(list: &mut Vec<Timed>, n: Timed) {
    if list.len() < notefx::MAX_NOTES_PER_KEY && !list.contains(&n) {
        list.push(n);
    }
}

impl NoteRoute {
    fn new(keys: u128) -> Self {
        Self { notes: (0..=127u8).map(|key| if keys & (1 << key) != 0 { vec![Timed::held(key)] } else { Vec::new() }).collect() }
    }

    fn retain(&self, keep: impl Fn(&Timed) -> bool) -> Self {
        Self { notes: self.notes.iter().map(|list| list.iter().copied().filter(&keep).collect()).collect() }
    }

    fn filter(&self, pitches: u128) -> Self {
        self.retain(|n| pitch_bit(i16::from(n.pitch)) & pitches != 0)
    }

    /// Velocityzone van een rackketen.
    fn filter_velocity(&self, (low, high): (u8, u8)) -> Self {
        if (low, high) == (1, 127) || (low, high) == (0, 127) {
            return self.clone();
        }
        self.retain(|n| (low..=high).contains(&n.velocity))
    }

    fn keys(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=127u8).filter(|&key| !self.notes[usize::from(key)].is_empty())
    }

    /// De toonhoogtes die knop `key` nu verstuurt.
    fn mask(&self, key: u8) -> u128 {
        self.notes[usize::from(key)].iter().fold(0, |mask, n| mask | pitch_bit(i16::from(n.pitch)))
    }

    fn transform(&mut self, map: impl Fn(u8) -> u128) {
        let outputs: [u128; 128] = std::array::from_fn(|note| map(note as u8));
        for list in &mut self.notes {
            let mut next = Vec::new();
            for n in list.iter() {
                for pitch in notes_in(outputs[usize::from(n.pitch)]) {
                    add_note(&mut next, Timed { pitch, ..*n });
                }
            }
            *list = next;
        }
    }

    /// Een vaste notenbewerking (toonhoogte, toonladder, akkoord met aanslagfactoren, filter).
    fn apply(&mut self, effect: &NoteTransform) {
        for list in &mut self.notes {
            let mut next = Vec::new();
            for n in list.iter() {
                for out in effect.apply(*n) {
                    add_note(&mut next, out);
                }
            }
            *list = next;
        }
    }

    /// Velocity of Note Length op elke noot; `None` laat de noot weg.
    fn shape(&mut self, f: impl Fn(Timed) -> Option<Timed>) {
        for list in &mut self.notes {
            let mut next = Vec::new();
            for n in list.iter() {
                if let Some(out) = f(*n) {
                    add_note(&mut next, Timed { shaped: true, ..out });
                }
            }
            *list = next;
        }
    }

    /// Arpeggiator per knop. `false` (route ongewijzigd) als hij een noot niet kan volgen.
    fn arpeggiate(&mut self, arp: &notefx::Arpeggiator) -> bool {
        let mut next = Vec::with_capacity(self.notes.len());
        for list in &self.notes {
            let Some(out) = arp.apply(list) else { return false };
            let mut kept = Vec::new();
            for n in out {
                add_note(&mut kept, n);
            }
            next.push(kept);
        }
        self.notes = next;
        true
    }

    fn merge(&mut self, other: NoteRoute) {
        for (list, more) in self.notes.iter_mut().zip(other.notes) {
            for n in more {
                add_note(list, n);
            }
        }
    }

    fn shaped(&self) -> NoteRoute {
        self.retain(|n| n.shaped)
    }

    fn drop_shaped(&mut self) {
        for list in &mut self.notes {
            list.retain(|n| !n.shaped);
        }
    }

    /// Alle noten beginnen bij het indrukken (geen vertraging door Note Length).
    fn at_press(&self) -> bool {
        self.notes.iter().flatten().all(Timed::at_press)
    }

    /// Alle noten hebben een vaste start en een vast einde na het indrukken.
    fn timed(&self) -> bool {
        self.notes.iter().flatten().all(|n| matches!((n.start, n.end), (Moment::Press(_), Moment::Press(_))))
    }
}

/// Waar en wanneer de noten van één knop een Resonator triggeren: (toonhoogte, start in tellen na
/// de druk). `None` = start pas bij loslaten; dat past niet in een lichtclip bij indrukken.
/// Dezelfde toonhoogte op hetzelfde moment telt één keer.
fn resonator_starts(notes: &[Timed]) -> Vec<(u8, Option<f64>)> {
    let mut out: Vec<(u8, Option<f64>)> = Vec::new();
    for n in notes {
        let at = match n.start {
            Moment::Press(s) if s.is_finite() => Some(s.max(0.0)),
            _ => None,
        };
        if !out.contains(&(n.pitch, at)) {
            out.push((n.pitch, at));
        }
    }
    out
}

fn notes_in(mut mask: u128) -> impl Iterator<Item = u8> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let n = mask.trailing_zeros() as u8;
        mask &= mask - 1;
        Some(n)
    })
}

fn pitch_bit(note: i16) -> u128 {
    if (0..=127).contains(&note) { 1 << note } else { 0 }
}

enum NoteTransform {
    Pitch {
        low: i16,
        high: i16,
        shift: i16,
    },
    /// `fold`: Ableton's Fold ("noten die meer dan zes halve tonen van de oorspronkelijke noot
    /// komen te liggen, worden een octaaf teruggevouwen"; voorbeeld in de handleiding: C3 → A3
    /// wordt A2).
    Scale {
        low: i16,
        high: i16,
        base: i16,
        shift: i16,
        map: [i16; 12],
        fold: bool,
    },
    /// Per extra noot: (verschuiving, aanslagfactor). Ableton's Chord: de aanslag van een extra
    /// noot is relatief, 1 %–200 % van de binnenkomende noot (opgeslagen als 0,01–2).
    Chord(Vec<(i16, f64)>),
    Filter(u128),
}

impl NoteTransform {
    fn outputs(&self, note: u8) -> u128 {
        let pitch = i16::from(note);
        match self {
            Self::Pitch { low, high, shift } if (*low..=*high).contains(&pitch) => pitch_bit(pitch + shift),
            Self::Pitch { .. } => 0,
            Self::Scale { low, high, base, shift, map, fold } if (*low..=*high).contains(&pitch) => {
                let pitch_class = (pitch - base).rem_euclid(12);
                let target = map[pitch_class as usize];
                if target < 0 {
                    return 0;
                }
                let mut out = pitch - pitch_class + target + shift;
                if *fold {
                    while out - pitch > 6 {
                        out -= 12;
                    }
                    while pitch - out > 6 {
                        out += 12;
                    }
                }
                pitch_bit(out)
            }
            Self::Scale { .. } => pitch_bit(pitch),
            Self::Chord(shifts) => shifts.iter().fold(pitch_bit(pitch), |mask, (shift, _)| mask | pitch_bit(pitch + shift)),
            Self::Filter(mask) => mask & pitch_bit(pitch),
        }
    }

    /// Bewerkt een noot met aanslag: alleen Chord verandert de aanslag (de extra noten). Een extra
    /// noot op een toonhoogte die al klinkt, komt er niet nog eens bij.
    fn apply(&self, n: Timed) -> Vec<Timed> {
        match self {
            Self::Chord(shifts) => {
                let mut out = vec![n];
                for &(shift, factor) in shifts {
                    let pitch = i16::from(n.pitch) + shift;
                    if !(0..=127).contains(&pitch) || out.iter().any(|o| i16::from(o.pitch) == pitch) {
                        continue;
                    }
                    // Afronding aangenomen (niet gemeten); minstens 1, anders zou het noot-uit zijn.
                    let velocity = (f64::from(n.velocity) * factor).round().clamp(1.0, 127.0) as u8;
                    out.push(Timed { pitch: pitch as u8, velocity, ..n });
                }
                out
            }
            _ => notes_in(self.outputs(n.pitch)).map(|pitch| Timed { pitch, ..n }).collect(),
        }
    }

    fn read(d: Node<'_>, automated: &HashSet<String>) -> Option<Self> {
        if d.children().any(|p| parameter_changes(p, automated)) {
            return None;
        }
        let value = |name: &str, default, min, max| {
            let v = match d.child(name) {
                Some(p) => p.val_i64("Manual")?,
                None => default,
            };
            (min..=max).contains(&v).then_some(v as i16)
        };
        let low = || value("Lowest", 0, 0, 127);
        match d.tag() {
            "MidiPitcher" if d.val_bool("UseCurrentScale/Manual") != Some(true) => {
                let low = low()?;
                Some(Self::Pitch { low, high: low + value("Range", 127, 0, 128)?, shift: value("Pitch", 0, -128, 128)? })
            }
            // Use Current Scale (Live 12: grondtoon en toonladder van de clip) wordt niet nagebootst:
            // geen project in het corpus gebruikt het en de toewijzing per toonladder is niet bekend.
            "MidiScale" if d.val_bool("UseCurrentScale/Manual") != Some(true) => {
                let low = low()?;
                let mut map = [0; 12];
                for (i, slot) in map.iter_mut().enumerate() {
                    *slot = d.child(&format!("Mapping.{i}"))?.val_i64("Manual").filter(|n| (-1..=12).contains(n))? as i16;
                }
                let fold = d.val_bool("Fold/Manual") == Some(true);
                Some(Self::Scale { low, high: low + value("Range", 128, 0, 128)?, base: value("Base", 0, 0, 11)?, shift: value("Transpose", 0, -36, 36)?, map, fold })
            }
            "MidiChord" if d.val_bool("UseCurrentScale/Manual") != Some(true) => {
                let mut shifts = Vec::new();
                for i in 1..=6 {
                    let shift = value(&format!("Shift{i}"), 0, -36, 36)?;
                    if shift != 0 {
                        let factor = match d.child(&format!("Velocity{i}")) {
                            Some(p) => p.val_f64("Manual").filter(|f| (0.01..=2.0).contains(f))?,
                            None => 1.0,
                        };
                        shifts.push((shift, factor));
                    }
                }
                Some(Self::Chord(shifts))
            }
            t if t.starts_with("MxDevice") && kaskobi::identify(&device_name(d)).kind == Kind::GridFilter => static_grid_filter(d, automated).map(|(mask, _)| Self::Filter(mask)),
            _ => None,
        }
    }
}

fn contains_tag(devices: Node<'_>, tag: &str) -> bool {
    devices.children().any(|d| d.tag() == tag)
}

/// Cachesleutel van Resonator-clips: vorm, Iris erna, noot, aanslag en of het de clips van het
/// loslaten zijn.
type ResonatorKey = (resonator::Resonator, Option<u32>, u8, u8, bool);

struct Builder<'r> {
    limits: &'r Limits,
    resolver: &'r Resolver,
    project: Project,
    assets: HashMap<PathBuf, String>,
    sample_keys: HashMap<String, usize>,
    light_files: HashMap<(PathBuf, kaskobi::LightFileSettings), Option<usize>>,
    bindings: HashMap<(usize, u8), Binding>,
    missing: Vec<String>,
    lights_unplaced_notes: usize,
    lights_other_channels: usize,
    /// Lichtsporen voor een ander extern apparaat (andere Launchpads): niet getoond.
    other_controller_tracks: usize,
    /// Lichtnoten op kanaal 2 (knipperen) of 3 (pulseren).
    lights_flash_pulse: usize,
    /// MIDIext-lichten met een "Shift" ≠ 0 of andere afwijkende instellingen (niet toegepast).
    midiext_shifted: usize,
    midiext_other: usize,
    /// Gegenereerde Resonator-clips per (vorm, noot) en het aantal pads dat er een start.
    /// Sleutel: vorm, Iris erna, noot, aanslag en of het de clips van het loslaten zijn.
    resonator_clips: HashMap<ResonatorKey, Vec<usize>>,
    resonator_pads: usize,
    iris_clips: std::collections::BTreeSet<usize>,
    iris_compiled: std::collections::BTreeSet<u32>,
    alternate_compiled: HashSet<u32>,
    note_transforms_compiled: HashSet<u32>,
    automated_targets: HashSet<String>,
    /// Kopieën van lichtclips in een Depths-laag: (bronclip, laag) → kopie.
    layered: HashMap<(usize, Depth), usize>,
    flags: Flags,
    /// EQ Eight-devices in de ketens rond de klank die nu gelezen wordt (buiten naar binnen).
    eq_stack: Vec<EqDevice>,
    /// Reverb-devices rond de klank die nu gelezen wordt (binnenste eerst), met hun device-index.
    reverb_stack: Vec<(u32, ReverbParams)>,
    /// Reverb-devices die in een klank zijn verwerkt.
    reverb_compiled: HashSet<u32>,
    /// Auto Filters die als vaste filter in een klank zijn verwerkt.
    filter_compiled: HashSet<u32>,
    /// Effecten (Delay, Saturator) in de ketens rond de klank die nu gelezen wordt (binnenste eerst).
    fx_stack: Vec<(u32, SoundFx)>,
    /// Wat na de padketen met elke klank van het padspoor gebeurt: Delay/Saturator op het spoor,
    /// effecten van de groepen en sends naar returns.
    track_fx: Vec<SoundFx>,
    /// Hetzelfde voor de audiosporen op de tijdlijn (alleen groepen en sends), per spoor-index.
    timeline_fx: HashMap<u32, Vec<SoundFx>>,
    /// Audio-effecten die in een klank verwerkt zijn, met hun plek voor het rapport.
    fx_place: HashMap<u32, (&'static str, &'static str)>,
    /// Returnsporen in de volgorde van de sends.
    returns: Vec<ReturnBus>,
    /// Per return: send vóór de fader (`SendsPre`).
    sends_pre: Vec<bool>,
    /// Hoorbare sends (spoor-index, return) die als parallelle tak in klanken zitten.
    sends_compiled: HashSet<(u32, usize)>,
    /// Hoorbare sends die niet na te bootsen zijn (fader of groep op 0, return naar return).
    sends_skipped: usize,
    /// Volume-automatisering van audiosporen die als volumeverloop in de klanken zit.
    volume_followed: HashSet<String>,
    /// Pads die via een Drum Rack in een pad klinken.
    nested_drums: usize,
    /// Drum-Rack-pads op "All Notes" met een Drum Rack erin.
    all_notes_pads: usize,
    /// Automatiseringslijnen van het audiospoor: doel-id → (beginwaarde, punten).
    envelopes: HashMap<String, Envelope>,
    /// Doel-id → index in `project.automations` (lijnen die een `Select` volgt).
    selected_automations: HashMap<String, usize>,
    /// Pads met een geautomatiseerde ketenkiezer (`Select`), en racks waar dat niet lukte.
    select_pads: usize,
    select_failed: usize,
    /// Automatiseringslijnen op ketenkiezers die een Multi Effect zelf bedient.
    cycled_automations: std::collections::BTreeSet<String>,
    /// Macrowaarden van de racks rond het device dat nu gelezen wordt (binnenste laatst);
    /// `None` voor een macro die geautomatiseerd of onbekend is.
    macro_stack: Vec<[Option<f64>; 8]>,
    /// Velocity- en Note Length-devices die in een lichtketen zijn nagebootst.
    shape_compiled: HashSet<u32>,
    /// Velocity-devices met een dynamische instelling vlak voor een Iris: de Iris gebruikt van de
    /// aanslag alleen aan/uit, dus de instelling maakt voor het licht niets uit.
    velocity_before_iris: HashSet<u32>,
    /// Lichtclips uit gevormde noten, met een cache op inhoud.
    shaped_clips: std::collections::BTreeSet<usize>,
    shaped_cache: HashMap<Vec<(u32, u8, u8)>, usize>,
    shaped_pads: usize,
    /// Kopieën van lichtclips met een Velocity erachter: (bronclip, device) → kopie.
    recolored: HashMap<(usize, u32), usize>,
    /// Lichtclips door een notenrack gestuurd: (bronclip, rack) → nieuwe clip (`None` = lukt niet).
    racked: HashMap<(usize, u32), Option<usize>>,
    /// Lichtclips die het laatste device van de vorige `lights`-keten maakte (noot, actie-index).
    tail_generated: Vec<(u8, usize)>,
    /// Pads waar een lichtclip door een notenrack ging.
    racked_pads: usize,
    /// Resonator-golven die later starten (noot uit een Arpeggiator of Note Length ervoor):
    /// (bronclip, vertraging in tikken) → verschoven kopie.
    delayed_clips: HashMap<(usize, u32), usize>,
    /// Resonator-noten die op hun eigen tijdstip starten (diagnose).
    resonator_timed: usize,
    /// Resonator-noten met een tijdstip dat niet in een lichtclip past (golf herhaalt of start
    /// bij loslaten): bij indrukken gestart, zoals eerder.
    resonator_untimed: usize,
    /// Lichtnoten die na een notenbewerking op een noot zonder plek op de Launchpad uitkomen
    /// (aantal, voorbeeldnoten).
    racked_unplaced: (usize, std::collections::BTreeSet<u8>),
    /// Devices in een lichtketen die uit staat of die een vaste ketenkiezer niet kiest.
    inactive_devices: HashSet<u32>,
    multi_light_compiled: HashSet<u32>,
    /// Note Length-devices in een klankketen waarvan de timing een paginawissel verschuift.
    audio_lengths_compiled: HashSet<u32>,
    /// Plekken van Iris-devices die niet nagebootst konden worden (voor het rapport).
    iris_gaps: Vec<String>,
    /// Iris direct na het rack dat nu omgezet wordt (eventueel via racks die er als laatste in
    /// staan): een Resonator aan het eind van een keten stuurt zijn noten daarheen.
    pending_iris: Option<std::rc::Rc<(u32, PaletteSequence)>>,
    /// Die Iris is door een Resonator gebruikt.
    pending_iris_used: bool,
    /// Iris-devices na een rack die de golf van een Resonator erin kleuren.
    iris_after_rack: usize,
    twist_pages: Vec<PageButton>,
    /// Drum Rack waarvan een macro de pagina is (document-index, macro) en de pagina die nu
    /// wordt ingelezen: ketenkiezers in de pads die (via hun macro's) aan die macro hangen, kiezen
    /// keten `pagina` (Bangarang: macro 1 = pagina, ook voor het lichtspoor).
    page_macro: Option<(u32, usize, usize)>,
    twist_compiled: HashSet<u32>,
    /// Multi-devices (Note-stand) die als wisselende noten in de klanken zijn verwerkt.
    multi_compiled: HashSet<u32>,
    /// Pitch-devices met een vaste verschuiving in de klankketen van een pad.
    audio_pitch_compiled: HashSet<u32>,
    /// Tempo Changers in de keten van een pad (een druk zet het tempo bij vrij spelen).
    tempo_changers_compiled: HashSet<u32>,
    /// Lichten uit een Apollo-project naast de Set: (bestand, knoppen).
    apollo_merged: Option<(String, usize)>,
}

/// Wat er met de audioclips van het arrangement gebeurd is (voor het rapport).
#[derive(Default)]
struct ArrangedAudio {
    skipped: usize,
    /// Clips met clipautomatisering (volume, panorama …): niet nagebootst.
    envelopes: usize,
    /// Clips die vooraf gerenderd worden (Warp, lus, fades): benaderd.
    rendered: usize,
    /// Per Warp-modus het aantal getijdrekte clips.
    stretched: Vec<(i64, usize)>,
    varying_rate: usize,
    looped: usize,
    faded: usize,
    curved: usize,
    crossfaded: usize,
    declicked: usize,
}

impl ArrangedAudio {
    fn note(&mut self, n: clip_audio::Notes) {
        let rendered = n.stretched.is_some() || n.varying_rate || n.looped || n.faded || n.crossfaded || n.declicked;
        self.rendered += usize::from(rendered);
        if let Some(mode) = n.stretched {
            match self.stretched.iter_mut().find(|(m, _)| *m == mode) {
                Some((_, c)) => *c += 1,
                None => self.stretched.push((mode, 1)),
            }
        }
        self.varying_rate += usize::from(n.varying_rate);
        self.looped += usize::from(n.looped);
        self.faded += usize::from(n.faded && !n.crossfaded);
        self.curved += usize::from(n.curved);
        self.crossfaded += usize::from(n.crossfaded);
        self.declicked += usize::from(n.declicked);
    }

    /// Regels in het rapport (als "devices", zodat ze met hun aantal en reden in de lijst staan).
    fn report(&self, r: &mut Report) {
        let mut stretched = self.stretched.clone();
        stretched.sort();
        for (mode, count) in stretched {
            let name = clip_audio::warp_mode_name(mode);
            for _ in 0..count {
                r.device(
                    &format!("Warp {name} (tijdrekken)"),
                    Support::Approximated,
                    &format!("audioclip in het arrangement op het tempo, de tempokaart en de warpmarkers gerekt met behoud van toonhoogte (eigen WSOLA, vooraf bij het laden); niet Abletons {name}-algoritme, dus transiënten, korrel en klankkleur wijken af bij grote verhoudingen; niet gemeten in Ableton"),
                );
            }
        }
        let lines: [(usize, &str, &str); 6] = [
            (
                self.varying_rate,
                "Warp Re-Pitch (wisselende snelheid)",
                "snelheid en toonhoogte volgen per stuk de warpmarkers en de tempokaart (bandbegrensde resampling, vooraf); niet gemeten in Ableton",
            ),
            (
                self.looped,
                "Cliplus (arrangement)",
                "van de startpositie tot het lus-einde, daarna steeds van lus-begin tot lus-einde; bij elke sprong 2 ms overvloeiing (of de vensteroverlap bij tijdrekken); niet gemeten in Ableton",
            ),
            (self.faded, "Clipfades (arrangement)", "Fade In en Fade Out lineair; lengte gelezen als tellen (Warp aan) of seconden (Warp uit), niet in Ableton nagemeten"),
            (self.curved, "Fadekromming (arrangement)", "kromming van de fade (Skew/Slope) niet nagebootst: lineair gespeeld"),
            (self.crossfaded, "Crossfade (arrangement)", "aangenomen symmetrisch rond de clipgrens met de lengte van de Fade In, beide clips lopen door tot over de grens; niet in Ableton nagemeten"),
            (self.declicked, "Declick (arrangement)", "standaardfade op de clipranden als korte fade van 4 ms (lengte aangenomen)"),
        ];
        for (count, name, note) in lines {
            for _ in 0..count {
                r.device(name, Support::Approximated, note);
            }
        }
    }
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
    bus_compressors: usize,
    /// Automatiseringslijnen die niets sturen wat PadPlay nodig heeft.
    automation_not_needed: usize,
    /// Lijnen op een rack met alleen Tempo Changers (het tempo volgt via de master).
    automation_via_tempo: usize,
    warped: bool,
    transpose_out_of_range: bool,
    sliced: bool,
    multisample: bool,
    guide_velocity: Option<u8>,
    /// Een lichtdevice krijgt zijn noot pas later (Note Length); PadPlay start het bij de druk.
    shaped_timing: bool,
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

    /// Audioclips van het arrangement. `tempo` is de tempokaart in tellen van het arrangement
    /// (niet verschoven): warpclips volgen die, clips zonder Warp spelen op hun eigen snelheid.
    fn arrangement_audio(&mut self, tracks: &[Node<'_>], tempo: &TempoMap) -> (Vec<TimelineAudio>, ArrangedAudio) {
        let mut audio = Vec::new();
        let mut stats = ArrangedAudio::default();
        for &track in tracks.iter().filter(|t| t.tag() == "AudioTrack" && t.val_bool("DeviceChain/Mixer/Speaker/Manual") != Some(false)) {
            let Some(events) = track.path("DeviceChain/MainSequencer/Sample/ArrangerAutomation/Events") else { continue };
            // Op volgorde per spoor: een crossfade hoort bij twee aangrenzende clips.
            let mut clips = Vec::new();
            for clip in events.children().filter(|c| c.tag() == "AudioClip" && c.val_bool("Disabled") != Some(true)) {
                match clip_audio::span(clip) {
                    Some((beat, len)) => clips.push((clip, beat, len)),
                    None => stats.skipped += 1,
                }
            }
            clips.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut edges = vec![clip_audio::Edges::default(); clips.len()];
            for i in 1..clips.len() {
                let ((_, prev_beat, prev_len), (clip, beat, len)) = (clips[i - 1], clips[i]);
                if ((prev_beat + prev_len) - beat).abs() < 1e-6
                    && let Some(xf) = clip_audio::crossfade(clip, beat, len, tempo)
                {
                    edges[i].lead = xf / 2.0;
                    edges[i].fade_in = Some(xf);
                    edges[i - 1].tail = xf / 2.0;
                    edges[i - 1].fade_out = Some(xf);
                }
            }
            for (&(clip, beat, len), &edge) in clips.iter().zip(&edges) {
                if audio.len() < 20_000
                    && let Some(a) = self.arrangement_clip(track, clip, beat, len, tempo, edge, &mut stats)
                {
                    if clip.path("Envelopes/Envelopes").is_some_and(|e| e.children().next().is_some()) {
                        stats.envelopes += 1;
                    }
                    audio.push(a);
                } else {
                    stats.skipped += 1;
                }
            }
        }
        audio.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        (audio, stats)
    }

    #[allow(clippy::too_many_arguments)]
    fn arrangement_clip(&mut self, track: Node<'_>, clip: Node<'_>, beat: f64, len: f64, tempo: &TempoMap, edges: clip_audio::Edges, stats: &mut ArrangedAudio) -> Option<TimelineAudio> {
        let planned = clip_audio::plan(clip, beat, len, tempo, edges)?;
        let sample_ref = clip.child("SampleRef")?;
        let rate = sample_ref.val_i64("DefaultSampleRate").filter(|r| (8_000..=384_000).contains(r))? as u32;
        let frames = sample_ref.val_i64("DefaultDuration").filter(|n| *n > 0)? as u64;
        let hz = f64::from(rate);
        let (start_frame, end_frame, transpose, render) = match planned.sound {
            clip_audio::ClipSound::Plain { start, consumed, transpose } => ((start * hz).round() as u64, (((start + consumed) * hz).round() as u64).min(frames), transpose, None),
            clip_audio::ClipSound::Render { clip, transpose } => {
                // Alleen het gebruikte deel van het bestand (buiten het bestand klinkt stilte).
                let (lo, hi) = clip.source_range();
                ((lo * hz).floor().max(0.0) as u64, ((hi * hz).ceil().max(0.0) as u64).min(frames), transpose, Some(clip))
            }
        };
        if end_frame <= start_frame {
            return None;
        }
        let (rel, abs) = file_ref(sample_ref);
        let Some(src) = self.resolver.resolve(rel.as_deref(), abs.as_deref()) else {
            self.missing(rel.as_deref().or(abs.as_deref()).unwrap_or("onbekende arrangement-audioclip"));
            return None;
        };
        let file = self.asset(&src);
        let gain = (clip.val_f64("SampleVolume").unwrap_or(1.0) * track.val_f64("DeviceChain/Mixer/Volume/Manual").unwrap_or(1.0)).clamp(0.0, 4.0) as f32;
        let pan = track.val_f64("DeviceChain/Mixer/Pan/Manual").unwrap_or(0.0).clamp(-1.0, 1.0) as f32;
        let (eq, reverb, fx) = self.timeline_effects(track, beat);
        let reverb = reverb.into_iter().map(|(_, p)| p).collect();
        let sample = self.add_sample(Sample {
            file,
            start: start_frame,
            end: end_frame,
            source_rate: rate,
            gain,
            pan,
            transpose: transpose as f32,
            vel_to_vol: 0.0,
            fade_in_ms: 0.0,
            fade_out_ms: 0.0,
            gate: false,
            looped: false,
            eq,
            reverb,
            fx,
            render,
        });
        stats.note(planned.notes);
        // Bij een crossfade begint de klank iets vóór de clip.
        Some(TimelineAudio { beat: planned.beat, len: len + (beat - planned.beat), sample })
    }

    /// Lineaire effecten op spoorniveau (EQ Eight, vaste Auto Filter, Reverb), vooraf in elke klank
    /// van dat spoor te rekenen. Ze zijn lineair en tijdsinvariant: per klank met volledige staart
    /// is gelijk aan op het hele spoor, en de volgorde onderling maakt niet uit. Geautomatiseerde
    /// galm telt niet mee. Delay en Saturator op het spoor komen in de derde lijst (in volgorde).
    fn track_effects(&mut self, track: Node<'_>) -> (Vec<EqDevice>, Vec<(u32, ReverbParams)>, Vec<SoundFx>) {
        let (mut eqs, mut revs, mut fx) = (Vec::new(), Vec::new(), Vec::new());
        let Some(devs) = track_devices(track) else { return (eqs, revs, fx) };
        for d in devs.children().filter(|d| is_on(*d)) {
            match d.tag() {
                "Delay" | "CrossDelay" => {
                    if let Some(p) = delay_device(d, self.project.bpm, &self.automated_targets) {
                        self.fx_place.insert(d.document_index(), ("Delay", "op het spoor"));
                        fx.push(SoundFx::Delay(p));
                    }
                }
                "Saturator" => {
                    if let Some(p) = saturator_device(d, &self.automated_targets) {
                        self.fx_place.insert(d.document_index(), ("Saturator", "op het spoor"));
                        fx.push(SoundFx::Saturator(p));
                    }
                }
                "Eq8" => eqs.extend(eq_device(d).filter(|e| !e.is_neutral())),
                "AutoFilter" => {
                    if let Some(e) = auto_filter_eq(d, &self.automated_targets) {
                        self.filter_compiled.insert(d.document_index());
                        eqs.push(e);
                    }
                }
                "Reverb" if !d.children().any(|p| parameter_changes(p, &self.automated_targets)) => {
                    if let Some(p) = reverb_device(d) {
                        self.reverb_compiled.insert(d.document_index());
                        revs.push((d.document_index(), p));
                    }
                }
                _ => {}
            }
        }
        (eqs, revs, fx)
    }

    /// Verwerkte devices onthouden voor het rapport (soort, plek).
    fn mark(&mut self, used: &[(u32, &'static str)], place: &'static str) {
        for &(i, tag) in used {
            match tag {
                "Reverb" => {
                    self.reverb_compiled.insert(i);
                }
                "AutoFilter" => {
                    self.filter_compiled.insert(i);
                }
                _ => {}
            }
            self.fx_place.entry(i).or_insert((tag, place));
        }
    }

    /// Parallelle takken voor de hoorbare sends van spoor of groep `t`. `after`: de lineaire
    /// versterking die PadPlay na dit punt nog op de droge klank toepast (de fader van `t`
    /// meegerekend); `fader`: de fader van `t` zoals PadPlay die toepast. Zo komt bij de return
    /// send × (klank na de devices van `t`, ná de fader of bij pre-fader ervóór) aan, maal het
    /// volume en panorama van de return.
    fn send_branches(&mut self, t: Node<'_>, after: f32, fader: f32) -> Vec<Branch> {
        let mut out = Vec::new();
        for (i, level) in audible_sends(t) {
            let Some(ret) = self.returns.get(i).cloned() else { continue };
            if !ret.audible || ret.volume <= 0.0 {
                continue;
            }
            if after < 1e-6 {
                self.sends_skipped += 1;
                continue;
            }
            let pre = self.sends_pre.get(i).copied().unwrap_or(false);
            let tap = if pre { 1.0 } else { fader };
            out.push(Branch { level: level * ret.volume * tap / after, pan: ret.pan, chain: ret.chain });
            self.mark(&ret.compiled, "return");
            self.sends_compiled.insert((t.document_index(), i));
        }
        out
    }

    /// Wat na de devices van `track` met zijn klank gebeurt en vooraf te rekenen is: de sends van
    /// het spoor (takken naar returns), dan per groep eromheen (binnenste eerst) de lineaire
    /// effecten van die groep en haar sends. Effecten van een groep gelden alleen voor de droge
    /// tak: in Ableton gaat een send rechtstreeks naar de return, buiten de groep om.
    /// `pad`: klanken van het padspoor; hun fader en de versterking van de groepen zitten dan in
    /// de bus na het optellen. Bij audiosporen op de tijdlijn zit alleen de fader van het spoor in
    /// de versterking van de klank.
    fn outer_fx(&mut self, track: Node<'_>, tracks: &[Node<'_>], pad: bool) -> Vec<SoundFx> {
        let groups = groups_of(track, tracks);
        let gains: Vec<f32> = groups.iter().map(|g| if pad { chain_gain(*g, &self.automated_targets) } else { 1.0 }).collect();
        let after = |k: usize| gains[k.min(gains.len())..].iter().product::<f32>();
        let mut rest: Vec<SoundFx> = Vec::new();
        for (k, g) in groups.iter().enumerate().rev() {
            let (chain, used) = track_devices(*g).map(|d| linear_chain(d, self.project.bpm, &self.automated_targets)).unwrap_or_default();
            self.mark(&used, "op de groep");
            let f = if pad { fader(*g) } else { 1.0 };
            let sends = self.send_branches(*g, f * after(k + 1), f);
            rest = with_sends(chain, rest, sends);
        }
        let f = fader(track);
        let sends = self.send_branches(track, f * after(0), f);
        with_sends(Vec::new(), rest, sends)
    }

    /// Volume-automatisering van een audiospoor als volumeverloop voor een clip die op tel `beat`
    /// begint, ten opzichte van de opgeslagen fader (die al in de versterking van de klank zit).
    /// Lineair tussen de punten, op het projecttempo.
    fn fader_envelope(&mut self, track: Node<'_>, beat: f64) -> Option<SoundFx> {
        let vol = track.path("DeviceChain/Mixer/Volume")?;
        let id = vol.path("AutomationTarget")?.attr("Id")?;
        let env = track.path("AutomationEnvelopes/Envelopes")?.children().find(|e| e.val("EnvelopeTarget/PointeeId") == Some(id))?;
        let (initial, points) = envelope_points(env)?;
        let manual = vol.val_f64("Manual").unwrap_or(1.0);
        // Een fader op −∞ geeft een stille klank; daar helpt geen verhouding meer.
        if manual < 1e-4 || (initial.is_none() && points.is_empty()) {
            return None;
        }
        let value = |b: f64| -> f64 {
            let Some(&(b0, v0)) = points.first() else { return initial.unwrap_or(manual) };
            if b <= b0 {
                return initial.unwrap_or(v0);
            }
            for w in points.windows(2) {
                let ((t0, v0), (t1, v1)) = (w[0], w[1]);
                if b <= t1 {
                    return if t1 - t0 > 1e-9 { v0 + (v1 - v0) * (b - t0) / (t1 - t0) } else { v1 };
                }
            }
            points.last().map_or(manual, |p| p.1)
        };
        let spb = 60.0 / self.project.bpm;
        let ratio = |v: f64| (v.clamp(0.0, 4.0) / manual) as f32;
        let mut out = vec![(0.0f32, ratio(value(beat)))];
        out.extend(points.iter().filter(|(b, _)| *b > beat).map(|&(b, v)| (((b - beat) * spb) as f32, ratio(v))));
        self.volume_followed.insert(id.to_string());
        if out.iter().all(|(_, g)| (g - 1.0).abs() < 1e-4) {
            return None;
        }
        Some(SoundFx::GainEnvelope(out))
    }

    /// EQ, galm en overige bewerkingen voor een audioclip op de tijdlijn: de effecten van het
    /// spoor, het volumeverloop van de fader, dan de groepen en sends.
    fn timeline_effects(&mut self, track: Node<'_>, beat: f64) -> (Vec<EqDevice>, Vec<(u32, ReverbParams)>, Vec<SoundFx>) {
        let (eq, reverb, mut fx) = self.track_effects(track);
        if let Some(env) = self.fader_envelope(track, beat) {
            fx.push(env);
        }
        fx.extend(self.timeline_fx.get(&track.document_index()).cloned().unwrap_or_default());
        (eq, reverb, fx)
    }

    /// Delay en Saturator in een padketen (in volgorde), vooraf in de klank.
    fn chain_sound_fx(&self, devs: Node<'_>) -> Vec<(u32, SoundFx)> {
        devs.children()
            .filter(|d| is_on(*d))
            .filter_map(|d| {
                match d.tag() {
                    "Delay" | "CrossDelay" => delay_device(d, self.project.bpm, &self.automated_targets).map(SoundFx::Delay),
                    "Saturator" => saturator_device(d, &self.automated_targets).map(SoundFx::Saturator),
                    _ => None,
                }
                .map(|f| (d.document_index(), f))
            })
            .collect()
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
        if transpose.abs() > 49.0 {
            self.flags.transpose_out_of_range = true;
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
            reverb: self.reverb_stack.iter().map(|(_, p)| *p).collect(),
            fx: self.fx_stack.iter().map(|(_, f)| f.clone()).chain(self.track_fx.iter().cloned()).collect(),
            render: None,
        };
        self.reverb_compiled.extend(self.reverb_stack.iter().map(|(i, _)| *i));
        for (i, f) in &self.fx_stack {
            let kind = if matches!(f, SoundFx::Saturator(_)) { "Saturator" } else { "Delay" };
            self.fx_place.entry(*i).or_insert((kind, "in de klank"));
        }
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
        let mut eqs: Vec<EqDevice> = Vec::new();
        for d in devs.children().filter(|d| is_on(*d)) {
            match d.tag() {
                "Eq8" => eqs.extend(eq_device(d).filter(|e| !e.is_neutral())),
                "AutoFilter" => {
                    if let Some(e) = auto_filter_eq(d, &self.automated_targets) {
                        self.filter_compiled.insert(d.document_index());
                        eqs.push(e);
                    }
                }
                _ => {}
            }
        }
        let pushed = eqs.len();
        self.eq_stack.extend(eqs);
        // Reverb in deze keten: vooraf in de klank berekend (buiten naar binnen; binnenste laatst
        // in de stapel, maar de galm van een buitenste keten hoort ná die van een binnenste).
        let revs: Vec<(u32, ReverbParams)> = devs.children().filter(|d| d.tag() == "Reverb" && is_on(*d)).filter_map(|d| reverb_device(d).map(|p| (d.document_index(), p))).collect();
        let pushed_rev = revs.len();
        for r in revs {
            self.reverb_stack.insert(0, r);
        }
        // Delay en Saturator in deze keten: ook vooraf in de klank (binnenste keten eerst).
        let chain_fx = self.chain_sound_fx(devs);
        let pushed_fx = chain_fx.len();
        self.fx_stack.splice(0..0, chain_fx);
        self.pad_chain_devices(devs, gain * util, note, depth, press);
        self.fx_stack.drain(..pushed_fx);
        self.reverb_stack.drain(..pushed_rev);
        self.eq_stack.truncate(self.eq_stack.len() - pushed);
    }

    fn pad_chain_devices(&mut self, devs: Node<'_>, gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) {
        let list: Vec<Node<'_>> = devs.children().filter(|d| is_on(*d)).collect();
        self.pad_chain_list(&list, gain, note, depth, press);
    }

    fn pad_chain_list(&mut self, list: &[Node<'_>], gain: f32, note: u8, depth: usize, press: &mut Vec<Action>) {
        let mut note = note;
        // Multi Effect vóór een Instrument Rack: per druk de volgende keten van dat rack.
        let mut cycle_next_rack = false;
        let mut direct = true;
        // Wanneer de noot na Note Length-devices begint (Disciple: Note Length → Note Length (bij
        // noot-uit) → Twist = paginawissel 100 ms na de druk). Leeg = onbekend.
        let mut timed = Some(notefx::Timed::held(note));
        let mut lengths: Vec<u32> = Vec::new();
        let mut i = 0;
        while let Some(&d) = list.get(i) {
            i += 1;
            match d.tag() {
                "MidiNoteLength" => match (timed, self.length_fx(d)) {
                    (Some(t), Some(l)) => {
                        timed = Some(l.apply(t));
                        lengths.push(d.document_index());
                    }
                    _ => {
                        timed = None;
                        direct = false;
                    }
                },
                "MidiRandom" if !cycle_next_rack => {
                    if let Some(offsets) = alternate_offsets(d, &self.automated_targets)
                        && let Some(&rack) = list.get(i).filter(|next| next.tag() == "InstrumentGroupDevice")
                        && !selector_ids(rack).iter().any(|id| self.envelopes.contains_key(id))
                        && self.audio_alternate(rack, gain, note, depth, offsets, press)
                    {
                        self.alternate_compiled.insert(d.document_index());
                        i += 1;
                    }
                }
                // Vaste transpositie over het hele bereik: de noot schuift op voor de rest van de
                // keten (Alone: Multi → Pitch −1 → Drum Rack kiest daarmee een andere pad).
                "MidiPitcher" if self.static_pitch(d).is_some() => {
                    let shift = self.static_pitch(d).unwrap_or(0);
                    let Some(shifted) = u8::try_from(i64::from(note) + shift).ok().filter(|n| *n <= 127) else { return };
                    note = shifted;
                    if shift != 0 {
                        self.audio_pitch_compiled.insert(d.document_index());
                    }
                }
                "OriginalSimpler" => {
                    if let Some(i) = self.simpler(d, gain) {
                        press.push(Action::PlaySample { sample: i });
                    }
                }
                "InstrumentGroupDevice" if self.page_macro.is_some_and(|(drum, m, _)| selector_reaches_macro(d, drum, m)) => {
                    let page = self.page_macro.map_or(0, |(_, _, page)| page);
                    self.rack_chains(d, gain, note, depth, page as i64, press);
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
                "DrumGroupDevice" if depth < 8 => {
                    // Drum Rack in een pad: de doorgegeven noot speelt de pad die erop luistert.
                    for db in branches(d).filter(|b| branch_audible(*b)) {
                        let Some(rn) = db.val_i64("BranchInfo/ReceivingNote") else { continue };
                        if 128 - rn != note as i64 {
                            continue;
                        }
                        let Some(inner) = branch_devices(db) else { continue };
                        let sending = db.val_i64("BranchInfo/SendingNote").unwrap_or(60).clamp(0, 127) as u8;
                        self.nested_drums += 1;
                        self.pad_chain(inner, gain * branch_volume(db), sending, depth + 1, press);
                    }
                }
                // Tempo Changer in de keten van een pad: bij vrij spelen zet de druk het tempo
                // (Squid Game: pad 36 op pagina 1 → 150, pad 51 op pagina 2 → 172 in 12 s).
                t if t.starts_with("MxDevice") && device_name(d).starts_with("Tempo Changer") && !d.child("On").is_some_and(|p| parameter_changes(p, &self.automated_targets)) => {
                    if let Some((bpm, ramp_ms, delay_ms)) = kaskobi::tempo_changer(d) {
                        press.push(Action::SetTempo { bpm, ramp_ms, delay_ms });
                        self.tempo_changers_compiled.insert(d.document_index());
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
                        Kind::Twist if direct => {
                            let delay = match timed.map(|t| t.start) {
                                Some(notefx::Moment::Press(0.0)) => Some(Delay::None),
                                Some(notefx::Moment::Press(t)) => Some(Delay::Beats(t)),
                                _ => None,
                            };
                            if let Some(delay) = delay
                                && let Some(page) = self.twist_page(d)
                            {
                                press.push(Action::SetPage { page, delay });
                                self.audio_lengths_compiled.extend(lengths.iter().copied());
                            }
                        }
                        Kind::MultiEffect if kaskobi::multi_effect_cycles(d) => cycle_next_rack = true,
                        kind @ (Kind::Multi | Kind::MultiEffect) if !cycle_next_rack => {
                            // Multi in de Note-stand en Multi Effect in de MIDI-stand: per druk de
                            // toonhoogte + 0, + 1 … (Count stappen) door de rest van de keten.
                            let count = if kind == Kind::Multi { kaskobi::multi_note_count(d) } else { kaskobi::multi_effect_midi_count(d) };
                            if let Some(count) = count {
                                let rest = &list[i..];
                                let variants: Vec<Vec<Action>> = (0..count)
                                    .map(|k| {
                                        let mut actions = Vec::new();
                                        if let Some(pitch) = note.checked_add(k).filter(|n| *n <= 127) {
                                            self.pad_chain_list(rest, gain, pitch, depth, &mut actions);
                                        }
                                        actions
                                    })
                                    .collect();
                                if variants.iter().any(|v| !v.is_empty()) && append_variants(press, variants) {
                                    self.multi_compiled.insert(d.document_index());
                                    return;
                                }
                            }
                            direct = false;
                        }
                        _ => {}
                    }
                }
                t if t.starts_with("Midi") => direct = false,
                _ => {}
            }
        }
    }

    /// Een Pitch-device met een vaste verschuiving over het hele notenbereik (geen toonladder,
    /// niets geautomatiseerd of aan een macro gekoppeld): de verschuiving in halve tonen.
    fn static_pitch(&self, d: Node<'_>) -> Option<i64> {
        let pitch = d.val_f64("Pitch/Manual")?;
        let full_range = d.val_f64("Lowest/Manual").unwrap_or(0.0) <= 0.0 && d.val_f64("Range/Manual").unwrap_or(127.0) >= 127.0;
        let fixed = d.val_bool("UseCurrentScale/Manual") != Some(true) && !d.children().any(|p| parameter_changes(p, &self.automated_targets));
        (full_range && fixed && pitch.fract() == 0.0 && pitch.abs() <= 48.0).then_some(pitch as i64)
    }

    fn twist_page(&mut self, device: Node<'_>) -> Option<usize> {
        let target = kaskobi::twist_page(device)?;
        if !self.twist_pages.iter().any(|p| p.page == target) || device.child("On").is_some_and(|p| parameter_changes(p, &self.automated_targets)) {
            return None;
        }
        self.twist_compiled.insert(device.document_index());
        Some(target)
    }

    fn audio_alternate(&mut self, rack: Node<'_>, gain: f32, note: u8, depth: usize, offsets: std::ops::Range<i16>, press: &mut Vec<Action>) -> bool {
        let chooser = rack.val_f64("ChainSelector/Manual").unwrap_or(0.0).round() as i64;
        if rack.subtree().any(|d| d.tag() == "MidiRandom") {
            return false;
        }
        let variants: Vec<Vec<Action>> = offsets
            .map(|offset| {
                let mut actions = Vec::new();
                if let Some(note) = note.checked_add_signed(offset as i8).filter(|n| *n <= 127) {
                    self.rack_chains(rack, gain, note, depth, chooser, &mut actions);
                }
                actions
            })
            .collect();
        if variants.iter().all(Vec::is_empty) {
            return false;
        }
        append_variants(press, variants)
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
        self.drum_rack_depth(page, drum, outer_gain, 0);
    }

    fn drum_rack_depth(&mut self, page: usize, drum: Node<'_>, outer_gain: f32, depth: usize) {
        for db in branches(drum) {
            let Some(rn) = db.val_i64("BranchInfo/ReceivingNote") else { continue };
            // "All Notes" (bewaard als 0): de pad laat elke noot door naar een Drum Rack erin
            // (Vize - Stars, pagina 5–8); de pads van die binnenste rack zijn de echte pads.
            if rn == 0 && depth < 4 && branch_audible(db) {
                let Some(devs) = branch_devices(db) else { continue };
                let eqs: Vec<EqDevice> = devs.children().filter(|d| d.tag() == "Eq8" && is_on(*d)).filter_map(eq_device).filter(|e| !e.is_neutral()).collect();
                let pushed = eqs.len();
                self.eq_stack.extend(eqs);
                let revs: Vec<(u32, ReverbParams)> = devs.children().filter(|d| d.tag() == "Reverb" && is_on(*d)).filter_map(|d| reverb_device(d).map(|p| (d.document_index(), p))).collect();
                let pushed_rev = revs.len();
                for r in revs {
                    self.reverb_stack.insert(0, r);
                }
                let chain_fx = self.chain_sound_fx(devs);
                let pushed_fx = chain_fx.len();
                self.fx_stack.splice(0..0, chain_fx);
                for inner in devs.children().filter(|d| d.tag() == "DrumGroupDevice" && is_on(*d)) {
                    self.all_notes_pads += 1;
                    self.drum_rack_depth(page, inner, outer_gain * branch_volume(db), depth + 1);
                }
                self.fx_stack.drain(..pushed_fx);
                self.reverb_stack.drain(..pushed_rev);
                self.eq_stack.truncate(self.eq_stack.len() - pushed);
                continue;
            }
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
        drops.into_iter().take(64).filter_map(|(_, drop)| self.light_file(d, drop, kaskobi::LightFileSettings::default())).collect()
    }

    fn multi_light_v3(&mut self, d: Node<'_>) -> Option<Action> {
        let b = kaskobi::blob(d);
        let setting = |name| kaskobi::param(d, name).or_else(|| kaskobi::blob_num(&b, name));
        if setting("Release Trigger") != Some(0.0)
            || d.child("On").is_some_and(|p| parameter_changes(p, &self.automated_targets))
            || d.child("ParameterList").is_some_and(|list| list.subtree().any(|p| p.child("Timeable").is_some_and(|t| parameter_changes(t, &self.automated_targets))))
        {
            return None;
        }
        let count = setting("Multi Sample Cycle Length").filter(|v| v.fract() == 0.0 && (1.0..=32.0).contains(v))? as usize;
        let mut slots = vec![None; count];
        for drop in d.descendants("MxDFullFileDrop") {
            let Some(num) = drop.val("Name").and_then(|v| v.strip_prefix("dropfile")).and_then(|v| v.parse::<usize>().ok()) else { continue };
            if let Some(slot) = num.checked_sub(1).and_then(|i| slots.get_mut(i)) {
                *slot = Some(drop);
            }
        }
        let variants: Vec<Vec<Action>> =
            slots.into_iter().map(|drop| drop.and_then(|file| self.light_file(d, file, kaskobi::LightFileSettings::default())).map(|clip| Action::StartLight { clip }).into_iter().collect()).collect();
        variants.iter().any(|v| !v.is_empty()).then_some(Action::Cycle { variants })
    }

    fn light_file(&mut self, d: Node<'_>, drop: Node<'_>, settings: kaskobi::LightFileSettings) -> Option<usize> {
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
        let key = (src.clone(), settings);
        if let Some(&known) = self.light_files.get(&key) {
            return known;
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
                self.light_files.insert(key, None);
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
            // Kanaal 2 en 3 zijn op de Launchpad knipperen en pulseren; andere kanalen hebben daar
            // geen bekende betekenis en blijven een vaste kleur.
            let mode = LightMode::from_channel(e.channel).unwrap_or_else(|| {
                if color != 0 {
                    self.lights_other_channels += 1;
                }
                LightMode::Static
            });
            if color != 0 && !mode.is_static() {
                self.lights_flash_pulse += 1;
            }
            events.push(LightEvent { tick: e.tick.min(u32::MAX as u64) as u32, note: e.a, color, rgb: None, mode });
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            return None;
        }
        let name = src.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        self.project.lights.push(LightClip {
            name,
            ticks_per_beat: midi.ticks_per_beat.max(1),
            events,
            skip_silence: settings.skip_silence,
            choke_group: settings.choke_group,
            follows_tempo: true,
            ..LightClip::default()
        });
        let i = self.project.lights.len() - 1;
        self.light_files.insert(key, Some(i));
        Some(i)
    }

    /// Multi Effect vóór een MIDI Effect Rack in de lichtketen: per druk de volgende keten (op
    /// volgorde van kiezerwaarde), net als bij het geluid. Elke pad krijgt één `Cycle` met per
    /// kiezerwaarde de lichtacties van die keten. `false` als het rack er niet op ingericht is.
    fn light_rack_cycle(&mut self, page: usize, rack: Node<'_>, route: &NoteRoute, direct: bool) -> bool {
        let mut values: Vec<i64> = branches(rack).filter_map(|b| selector(b).map(|s| s.0)).filter(|v| (0..=127).contains(v)).collect();
        values.sort_unstable();
        values.dedup();
        if values.len() < 2 || values.len() > 64 {
            return false;
        }
        let notes: Vec<u8> = route.keys().collect();
        let mut per_note: HashMap<u8, Vec<Vec<Action>>> = HashMap::new();
        self.enter_rack(rack);
        for &v in &values {
            let before: HashMap<u8, usize> = notes.iter().map(|&n| (n, self.bindings.get(&(page, n)).map_or(0, |b| b.press.len()))).collect();
            for b in branches(rack) {
                if !selector(b).is_none_or(|(s0, s1)| (s0..=s1).contains(&v)) {
                    continue;
                }
                let branch_route = route.filter(range_mask(key_range(b)));
                if branch_route.keys().next().is_some()
                    && let Some(inner) = branch_devices(b)
                {
                    self.lights(page, inner, branch_route, direct);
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
        self.leave_rack();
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

    fn light_alternate(&mut self, page: usize, rack: Node<'_>, route: &NoteRoute, direct: bool, offsets: std::ops::Range<i16>) -> bool {
        if rack.subtree().any(|d| d.tag() == "MidiRandom" || d.tag().starts_with("MxDevice") && matches!(kaskobi::identify(&device_name(d)).kind, Kind::MultiMidi | Kind::MultiEffect | Kind::Depths))
            || selector_ids(rack).iter().any(|id| self.automated_targets.contains(id))
        {
            return false;
        }
        let chooser = rack.val_f64("ChainSelector/Manual").unwrap_or(0.0).round() as i64;
        let notes: Vec<_> = route.keys().map(|note| (note, self.bindings.get(&(page, note)).map_or(0, |b| b.press.len()))).collect();
        let mut variants = vec![Vec::new(); notes.len()];
        self.enter_rack(rack);
        for offset in offsets {
            let mut shifted = route.clone();
            shifted.transform(|note| pitch_bit(i16::from(note) + offset));
            for branch in branches(rack).filter(|b| branch_audible(*b) && selector(*b).is_none_or(|(lo, hi)| (lo..=hi).contains(&chooser))) {
                let branch_route = shifted.filter(range_mask(key_range(branch)));
                if branch_route.keys().next().is_some()
                    && let Some(inner) = branch_devices(branch)
                {
                    self.lights(page, inner, branch_route, direct);
                }
            }
            for (&(note, before), variants) in notes.iter().zip(&mut variants) {
                variants.push(self.bindings.get_mut(&(page, note)).map_or_else(Vec::new, |b| b.press.split_off(before)));
            }
        }
        self.leave_rack();
        let mut compiled = false;
        for ((note, _), variants) in notes.into_iter().zip(variants) {
            if variants.iter().any(|v| !v.is_empty()) {
                compiled |= append_variants(&mut self.binding(page, note).press, variants);
            }
        }
        compiled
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

    /// Gegenereerde Resonator-clips voor één pad (één keer per vorm, Iris erna, noot en aanslag).
    /// `release`: de clips van het loslaten (uit-golf van v3.0/v3.0.1 bij `Hold`).
    fn resonator_clips(&mut self, config: resonator::Resonator, iris: Option<(u32, &PaletteSequence)>, note: u8, velocity: u8, release: bool) -> Vec<usize> {
        let key = (config, iris.map(|(index, _)| index), note, velocity, release);
        if let Some(clips) = self.resonator_clips.get(&key) {
            return clips.clone();
        }
        let clips = match (iris, release) {
            (_, true) => config.release_clips(note, self.project.bpm),
            (Some((_, seq)), false) => config.note_clip(note, velocity, self.project.bpm, Some(seq)).into_iter().collect(),
            (None, false) => config.make_clips(note, velocity, self.project.bpm),
        };
        if clips.is_empty() || self.project.lights.len() + clips.len() > self.limits.max_light_clips {
            return Vec::new();
        }
        let first = self.project.lights.len();
        self.project.lights.extend(clips);
        let indices: Vec<usize> = (first..self.project.lights.len()).collect();
        self.resonator_clips.insert(key, indices.clone());
        indices
    }

    /// Waarde van een deviceparameter zoals die bij het spelen geldt. Een macrotoewijzing
    /// (`KeyMidi` op kanaal 16, macro-index in `NoteOrController`) leest de macro van het
    /// omringende rack, geschaald naar het opgeslagen bereik. `None` als de waarde tijdens het
    /// spelen verandert (automatisering, MIDI-toewijzing of een macro die zelf verandert).
    fn param_value(&self, p: Node<'_>) -> Option<f64> {
        let number = |s: &str| match s {
            "true" => Some(1.0),
            "false" => Some(0.0),
            s => s.parse::<f64>().ok().filter(|v| v.is_finite()),
        };
        if parameter_automated(p, &self.automated_targets) {
            return None;
        }
        if let Some(key) = p.child("KeyMidi") {
            let value = self.mapped_macro(key)?;
            let low = p.val_f64("MidiControllerRange/Min")?;
            let high = p.val_f64("MidiControllerRange/Max")?;
            return Some(low + value.clamp(0.0, 127.0) / 127.0 * (high - low));
        }
        // Live 9: de beginwaarde staat in een gebeurtenis vóór het begin van het arrangement.
        let initial = p.path("ArrangerAutomation/Events").and_then(|events| events.children().filter(|e| e.attr("Time").and_then(|t| t.parse::<f64>().ok()).is_some_and(|t| t < 0.0)).last());
        match initial {
            Some(e) => number(e.attr("Value")?),
            None => number(p.val("Manual")?),
        }
    }

    fn mapped_macro(&self, key: Node<'_>) -> Option<f64> {
        if key.val_i64("Channel") != Some(16) || key.val_bool("IsNote") == Some(true) {
            return None;
        }
        let index = usize::try_from(key.val_i64("NoteOrController")?).ok()?;
        *self.macro_stack.last()?.get(index)?
    }

    /// Parameter `name` van device `d`; `default` als het device hem niet opslaat.
    fn device_value(&self, d: Node<'_>, name: &str, default: f64) -> Option<f64> {
        match d.child(name) {
            Some(p) => self.param_value(p),
            None => Some(default),
        }
    }

    /// Macro's van een rack in de huidige context (ook macro's die aan een buitenste macro hangen).
    fn enter_rack(&mut self, rack: Node<'_>) {
        let values = std::array::from_fn(|i| rack.child(&format!("MacroControls.{i}")).and_then(|p| self.param_value(p)));
        self.macro_stack.push(values);
    }

    fn leave_rack(&mut self) {
        self.macro_stack.pop();
    }

    /// Ableton's Velocity met vaste instellingen. Random is willekeurig: benaderd zonder afwijking
    /// (het midden van de spreiding), gemeld in het rapport. Drive en Compand alleen waar de
    /// uitkomst bekend is (zie [`notefx::Velocity::exact`]).
    fn velocity_fx(&self, d: Node<'_>) -> Option<notefx::Velocity> {
        let value = |name, default| self.device_value(d, name, default);
        value("Random", 0.0)?;
        let curved = [value("Drive", 0.0)?, value("Compand", 0.0)?].iter().any(|v| *v != 0.0);
        let mode = value("Mode", 0.0)?.round();
        let operation = value("Operation", 0.0)?.round();
        if !(0.0..=2.0).contains(&mode) || !(0.0..=2.0).contains(&operation) {
            return None;
        }
        Some(notefx::Velocity {
            mode: mode as u8,
            notes: operation != 1.0,
            lowest: value("Lowest", 0.0)?,
            range: value("Range", 127.0)?,
            out_low: value("MinOut", 0.0)?,
            out_high: value("MaxOut", 127.0)?,
            curved,
        })
    }

    /// Ableton's Note Length met vaste instellingen. Key Scale (lengte per toonhoogte) wordt niet
    /// nagebootst; een lengte in milliseconden telt op het projecttempo.
    fn length_fx(&self, d: Node<'_>) -> Option<notefx::Length> {
        let value = |name, default| self.device_value(d, name, default);
        let on_release = value("Mode", 0.0)? >= 0.5;
        if on_release && value("DecayKeyScale", 0.0)? != 0.0 {
            return None;
        }
        let beats = if value("SyncState", 0.0)? >= 0.5 { notefx::synced_beats(value("SyncedLength", 4.0)?) } else { value("TimeLength", 100.0)? / 1000.0 * self.project.bpm.max(1.0) / 60.0 };
        let gate = value("Gate", 100.0)? / 100.0;
        (beats > 0.0 && gate > 0.0).then_some(notefx::Length { on_release, beats: beats * gate })
    }

    /// Ableton's Arpeggiator met vaste instellingen (zie [`notefx::Arpeggiator`]).
    fn arp_fx(&self, d: Node<'_>) -> Option<notefx::Arpeggiator> {
        let value = |name, default| {
            let Some(p) = d.child(name) else { return Some(default) };
            if let Some(key) = p.child("KeyMidi") {
                self.mapped_macro(key)?;
                if parameter_automated(p, &self.automated_targets) {
                    return None;
                }
                // De momentopname bevat de uiteindelijke waarde voor enum-, aan/uit- en
                // niet-lineaire parameters. Zonder bewegende macro blijft die stand vast.
                return match p.val("Manual")? {
                    "true" => Some(1.0),
                    "false" => Some(0.0),
                    n => n.parse::<f64>().ok().filter(|v| v.is_finite()),
                };
            }
            self.param_value(p)
        };
        if value("On", 1.0)? != 1.0 {
            return None;
        }
        let integer = |v: f64| (v.fract() == 0.0).then_some(v);
        // Up, Down of Diverge, vrije snelheid, geen Retrigger, Hold, aanslagverloop,
        // patroonverschuiving, groove of toonladder.
        let style = match value("Mode", 0.0)? {
            0.0 => notefx::ArpStyle::Up,
            1.0 => notefx::ArpStyle::Down,
            7.0 => notefx::ArpStyle::Diverge,
            _ => return None,
        };
        let off = |name| value(name, 0.0).is_some_and(|v| v == 0.0);
        if !["SyncState", "Retrigger", "Hold", "VelocitySwitch", "PatternOffset", "Groove", "TransposeMode"].into_iter().all(off) || d.val_bool("UseCurrentScale/Manual") == Some(true) {
            return None;
        }
        let ms = value("FreeRate", 0.0).filter(|v| *v > 0.0)?;
        let gate = value("Gate", 100.0).filter(|v| *v > 0.0)? / 100.0;
        let repeats = integer(value("RepeatCount", 0.0)?).filter(|v| (1.0..=64.0).contains(v))? as u32;
        let steps = integer(value("TransposeSteps", 0.0)?).filter(|v| (0.0..=16.0).contains(v))? as u8;
        let distance = integer(value("TransposeDistance", 0.0)?).filter(|v| (-48.0..=48.0).contains(v))? as i16;
        Some(notefx::Arpeggiator { style, rate: ms / 1000.0 * self.project.bpm.max(1.0) / 60.0, gate, repeats, steps, distance })
    }

    /// Velocity, Note Length of Arpeggiator op de noten van een lichtketen. `false` als het niet lukt.
    fn shape_route(&self, d: Node<'_>, route: &mut NoteRoute) -> bool {
        match d.tag() {
            "MidiArpeggiator" => match self.arp_fx(d) {
                Some(arp) => return route.arpeggiate(&arp),
                None => return false,
            },
            "MidiVelocity" => match self.velocity_fx(d) {
                Some(v) if route.notes.iter().flatten().all(|n| v.exact(n.velocity)) => route.shape(|n| v.apply(n.velocity).map(|velocity| Timed { velocity, ..n })),
                _ => return false,
            },
            "MidiNoteLength" => match self.length_fx(d) {
                Some(l) => route.shape(|n| Some(l.apply(n))),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// Een lichtclip die `beats` tellen na de druk begint (een kopie met verschoven tikken). Alleen
    /// voor clips die één keer aflopen: herhalen, een uit-golf, stilte overslaan of een chokegroep
    /// hangen aan het moment van starten en blijven daarom bij indrukken (`None`).
    fn delayed_clip(&mut self, clip: usize, beats: f64) -> Option<usize> {
        let source = self.project.lights.get(clip)?;
        if source.skip_silence || source.repeat_ticks.is_some() || source.loop_from != 0 || !source.release_wave.is_empty() || source.choke_group.is_some() {
            return None;
        }
        let ticks = (beats * f64::from(source.ticks_per_beat.max(1))).round();
        if !(1.0..=f64::from(u32::MAX / 2)).contains(&ticks) {
            return None;
        }
        let ticks = ticks as u32;
        if let Some(&i) = self.delayed_clips.get(&(clip, ticks)) {
            return Some(i);
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            return None;
        }
        let mut copy = source.clone();
        for e in &mut copy.events {
            e.tick = e.tick.saturating_add(ticks);
        }
        copy.name = format!("{} (+{ticks} tikken)", source.name);
        self.project.lights.push(copy);
        let i = self.project.lights.len() - 1;
        self.delayed_clips.insert((clip, ticks), i);
        Some(i)
    }

    /// Is de uitkomst van de Velocity bekend voor elke kleur van deze net gestarte lichtclips?
    fn clips_exact(&self, page: usize, started: &[(u8, usize)], v: &notefx::Velocity) -> bool {
        started.iter().all(|&(note, index)| match self.bindings.get(&(page, note)).and_then(|b| b.press.get(index)) {
            Some(&Action::StartLight { clip }) => self.project.lights.get(clip).is_none_or(|c| c.events.iter().filter(|e| e.rgb.is_none() && e.color != 0).all(|e| v.exact(e.color))),
            _ => true,
        })
    }

    /// Een Velocity die PadPlay niet kan volgen (Random, Drive, Compand, een geautomatiseerde of
    /// via een macro bewogen instelling), maar waarvan de noten alleen nog via vaste
    /// notenbewerkingen naar een Iris gaan. De Iris-patch gebruikt de aanslag alleen als aan/uit
    /// (`> 0`) en haalt de kleuren uit zijn tabellen. Zolang de stand vast niet Gate is, laat de
    /// Velocity geen noot weg en blijft elke aanslag 1–127 (Live-noten hebben geen aanslag 0); de
    /// timing verandert hij nooit. Dan maakt de Velocity voor het licht niets uit.
    fn velocity_only_feeds_iris<'a>(&self, d: Node<'a>, mut rest: impl Iterator<Item = Node<'a>>) -> bool {
        // `Mode` 1 = Gate (kan noten weglaten); `Operation` kiest alleen noot-aan of loslaten.
        if d.tag() != "MidiVelocity" || self.device_value(d, "Mode", 0.0).is_none_or(|mode| mode.round() == 1.0) {
            return false;
        }
        rest.find(|n| NoteTransform::read(*n, &self.automated_targets).is_none()).is_some_and(|n| kaskobi::identify(&device_name(n)).kind == Kind::Iris)
    }

    /// Een lichtclip met een Velocity erachter: elke kleur (aanslag) door het effect.
    fn recolored_clip(&mut self, clip: usize, v: notefx::Velocity, device: u32) -> usize {
        if let Some(&i) = self.recolored.get(&(clip, device)) {
            return i;
        }
        let Some(source) = self.project.lights.get(clip) else { return clip };
        if self.project.lights.len() >= self.limits.max_light_clips {
            return clip;
        }
        let mut copy = source.clone();
        for e in copy.events.iter_mut().filter(|e| e.rgb.is_none() && e.color != 0) {
            e.color = v.apply(e.color).unwrap_or(0);
        }
        self.project.lights.push(copy);
        let i = self.project.lights.len() - 1;
        self.recolored.insert((clip, device), i);
        i
    }

    /// Noten (aanslag = kleur) door een notenrack: keyrange en aanslagbereik per keten, Velocity,
    /// Note Length, Arpeggiator, vaste notenbewerkingen en geneste racks. `None` als iets in het
    /// rack niet statisch na te bootsen is.
    fn rack_notes(&mut self, rack: Node<'_>, notes: &[Timed], shaped: &mut Vec<u32>, transforms: &mut Vec<u32>, inactive: &mut Vec<u32>) -> Option<Vec<Timed>> {
        if selector_ids(rack).iter().any(|id| self.automated_targets.contains(id)) {
            return None;
        }
        self.enter_rack(rack);
        let out = self.rack_notes_inner(rack, notes, shaped, transforms, inactive);
        self.leave_rack();
        out
    }

    fn rack_notes_inner(&mut self, rack: Node<'_>, notes: &[Timed], shaped: &mut Vec<u32>, transforms: &mut Vec<u32>, inactive: &mut Vec<u32>) -> Option<Vec<Timed>> {
        let chooser = rack.val_i64("ChainSelector/Manual").unwrap_or(0);
        let active = |b: &Node<'_>| branch_audible(*b) && selector(*b).is_none_or(|(lo, hi)| (lo..=hi).contains(&chooser));
        let mut out = Vec::new();
        for branch in branches(rack) {
            if !active(&branch) {
                inactive.extend(branch.subtree().map(|n| n.document_index()));
                continue;
            }
            let (klo, khi) = key_range(branch);
            let (vlo, vhi) = velocity_range(branch);
            let mut ns: Vec<Timed> = notes.iter().filter(|n| (klo..=khi).contains(&n.pitch) && (vlo..=vhi).contains(&n.velocity)).copied().collect();
            let devices = branch_devices(branch)?;
            for d in devices.children().filter(|d| is_on(*d)) {
                ns = self.device_notes(d, ns, shaped, transforms, inactive)?;
            }
            out.extend(ns);
        }
        Some(out)
    }

    /// Noten door één vast notendevice: Velocity, Note Length, Arpeggiator, een notenrack of een
    /// vaste toonhoogte-, toonladder- of akkoordbewerking. `None` als dat niet statisch kan.
    fn device_notes(&mut self, d: Node<'_>, ns: Vec<Timed>, shaped: &mut Vec<u32>, transforms: &mut Vec<u32>, inactive: &mut Vec<u32>) -> Option<Vec<Timed>> {
        let out: Vec<Timed> = match d.tag() {
            "MidiVelocity" => {
                let v = self.velocity_fx(d).filter(|v| ns.iter().all(|n| v.exact(n.velocity)))?;
                shaped.push(d.document_index());
                ns.into_iter().filter_map(|n| v.apply(n.velocity).map(|velocity| Timed { velocity, ..n })).collect()
            }
            "MidiNoteLength" => {
                let l = self.length_fx(d)?;
                shaped.push(d.document_index());
                ns.into_iter().map(|n| l.apply(n)).collect()
            }
            "MidiArpeggiator" => {
                let a = self.arp_fx(d)?;
                let mut next = Vec::new();
                for n in &ns {
                    next.extend(a.apply(std::slice::from_ref(n))?);
                }
                shaped.push(d.document_index());
                next
            }
            "MidiEffectGroupDevice" => self.rack_notes(d, &ns, shaped, transforms, inactive)?,
            _ => {
                let effect = NoteTransform::read(d, &self.automated_targets)?;
                transforms.push(d.document_index());
                ns.iter().flat_map(|n| effect.apply(*n)).collect()
            }
        };
        (out.len() <= notefx::MAX_NOTES_PER_KEY * 8).then_some(out)
    }

    /// Een lichtclip uit een lichtbestand door een notendevice (zie [`Self::device_notes`]).
    /// Alleen vaste paletkleuren: RGB-, knipper- en pulslichten blijven zoals ze zijn (`None`).
    fn racked_clip(&mut self, clip: usize, device: Node<'_>, shaped: &mut Vec<u32>, transforms: &mut Vec<u32>, inactive: &mut Vec<u32>) -> Option<usize> {
        let key = (clip, device.document_index());
        if let Some(&done) = self.racked.get(&key) {
            return done;
        }
        let result = (|| {
            let source = self.project.lights.get(clip)?.clone();
            if source.events.iter().any(|e| e.rgb.is_some() || !e.mode.is_static()) || source.depth.is_some() {
                return None;
            }
            let notes = notefx::clip_notes(&source)?;
            let mut out = self.device_notes(device, notes, shaped, transforms, inactive)?;
            // Noten die na de bewerking geen knop op de Launchpad hebben (Virtual Riot, pagina 7:
            // een toonhoogte +19 in een rack maakt van de rechterknop 106 de noot 125) lichten
            // daar niets op: weglaten en melden.
            let unplaced = out.iter().filter(|n| note_to_pad(n.pitch).is_none() && n.velocity > 0).count();
            if unplaced > 0 {
                self.racked_unplaced.0 += unplaced;
                self.racked_unplaced.1.extend(out.iter().filter(|n| note_to_pad(n.pitch).is_none()).map(|n| n.pitch));
                out.retain(|n| note_to_pad(n.pitch).is_some());
            }
            let copy = notefx::notes_clip(&source, &out)?;
            if self.project.lights.len() >= self.limits.max_light_clips {
                return None;
            }
            self.project.lights.push(copy);
            Some(self.project.lights.len() - 1)
        })();
        self.racked.insert(key, result);
        result
    }

    /// Een notendevice (of notenrack) direct na lichtclips uit een lichtbestand: de noten van die
    /// clips gaan erdoor (zoals in Ableton) en de uitkomst vervangt de clips. `false` als het niet
    /// lukt; dan verandert er niets.
    fn rack_on_light_clips(&mut self, page: usize, device: Node<'_>, generated: &[(u8, usize)]) -> bool {
        let (mut shaped, mut transforms, mut inactive) = (Vec::new(), Vec::new(), Vec::new());
        let mut replace = Vec::new();
        for &(note, index) in generated {
            let Some(&Action::StartLight { clip }) = self.bindings.get(&(page, note)).and_then(|b| b.press.get(index)) else { continue };
            match self.racked_clip(clip, device, &mut shaped, &mut transforms, &mut inactive) {
                Some(copy) => replace.push((note, index, copy)),
                None => return false,
            }
        }
        if replace.is_empty() {
            return false;
        }
        self.racked_pads += replace.len();
        for (note, index, clip) in replace {
            if let Some(b) = self.bindings.get_mut(&(page, note)) {
                b.press[index] = Action::StartLight { clip };
            }
        }
        // Cache-treffers geven geen devices terug: dan zijn ze bij de eerste keer al geteld.
        self.shape_compiled.extend(shaped);
        self.note_transforms_compiled.extend(transforms);
        self.inactive_devices.extend(inactive);
        true
    }

    fn shaped_clip(&mut self, clip: LightClip) -> Option<usize> {
        let key: Vec<_> = clip.events.iter().map(|e| (e.tick, e.note, e.color)).collect();
        if let Some(&i) = self.shaped_cache.get(&key) {
            return Some(i);
        }
        if self.project.lights.len() >= self.limits.max_light_clips {
            return None;
        }
        self.project.lights.push(clip);
        let i = self.project.lights.len() - 1;
        self.shaped_cache.insert(key, i);
        self.shaped_clips.insert(i);
        Some(i)
    }

    /// Gevormde noten die het eind van de lichtketen halen, gaan als licht naar de Launchpad.
    fn emit_shaped(&mut self, page: usize, route: &NoteRoute) {
        for key in route.keys().filter(|&k| note_to_pad(k).is_some() && !(100..=107).contains(&k)).collect::<Vec<_>>() {
            let notes: Vec<Timed> = route.notes[usize::from(key)].iter().copied().filter(|n| n.shaped).collect();
            let clips = notefx::compile(&format!("Noten {key}"), &notes, |pitch| note_to_pad(pitch).is_some());
            let press = clips.press.and_then(|c| self.shaped_clip(c));
            let held = clips.held.and_then(|c| self.shaped_clip(c));
            let release = clips.release.and_then(|c| self.shaped_clip(c));
            if press.is_none() && held.is_none() && release.is_none() {
                continue;
            }
            self.shaped_pads += 1;
            let b = self.binding(page, key);
            b.press.extend([press, held].into_iter().flatten().map(|clip| Action::StartLight { clip }));
            b.release.extend(held.map(|clip| Action::StopLight { clip }).into_iter().chain(release.map(|clip| Action::StartLight { clip })));
        }
    }

    /// Een rack met alleen notenbewerkingen (toonhoogte, Velocity, Note Length, geneste racks)
    /// levert MIDI aan het volgende apparaat.
    fn light_note_rack(&mut self, rack: Node<'_>, route: &NoteRoute) -> Option<NoteRoute> {
        if selector_ids(rack).iter().any(|id| self.automated_targets.contains(id)) || !branches(rack).any(|b| branch_devices(b).is_some()) {
            return None;
        }
        self.enter_rack(rack);
        let output = self.note_rack_output(rack, route);
        self.leave_rack();
        output
    }

    fn note_rack_output(&mut self, rack: Node<'_>, route: &NoteRoute) -> Option<NoteRoute> {
        let chooser = rack.val_i64("ChainSelector/Manual").unwrap_or(0);
        let mut output = NoteRoute::new(0);
        let mut compiled = Vec::new();
        let mut shaped = Vec::new();
        let active = |b: &Node<'_>| branch_audible(*b) && selector(*b).is_none_or(|(lo, hi)| (lo..=hi).contains(&chooser));
        // Ketens die uit staan of die de vaste ketenkiezer niet kiest, doen in Ableton niets.
        let inactive: Vec<u32> = branches(rack).filter(|b| !active(b)).flat_map(|b| b.subtree().map(|n| n.document_index()).collect::<Vec<_>>()).collect();
        for branch in branches(rack).filter(active) {
            let mut branch_route = route.filter(range_mask(key_range(branch))).filter_velocity(velocity_range(branch));
            let devices = branch_devices(branch)?;
            for d in devices.children().filter(|d| is_on(*d)) {
                match d.tag() {
                    "MidiVelocity" | "MidiNoteLength" | "MidiArpeggiator" => {
                        if !self.shape_route(d, &mut branch_route) {
                            return None;
                        }
                        shaped.push(d.document_index());
                    }
                    "MidiEffectGroupDevice" => branch_route = self.light_note_rack(d, &branch_route)?,
                    _ => {
                        let effect = NoteTransform::read(d, &self.automated_targets)?;
                        branch_route.apply(&effect);
                        compiled.push(d.document_index());
                    }
                }
            }
            output.merge(branch_route);
        }
        self.note_transforms_compiled.extend(compiled);
        self.shape_compiled.extend(shaped);
        self.inactive_devices.extend(inactive);
        Some(output)
    }

    /// Lichtketens bewaren per fysieke pad de MIDI-noten die naar het volgende apparaat gaan.
    /// Geeft de door Velocity of Note Length gevormde noten die uit de keten komen.
    fn lights(&mut self, page: usize, devices: Node<'_>, mut route: NoteRoute, mut direct: bool) -> NoteRoute {
        // Hoeveel acties elke noot al had: wat er in deze keten bijkomt, kan een Depths Selector
        // verderop in een laag zetten.
        let before: Vec<(u8, usize)> = route.keys().map(|n| (n, self.bindings.get(&(page, n)).map_or(0, |b| b.press.len()))).collect();
        let mut cycle_next_rack = false;
        let active: Vec<_> = devices.children().filter(|d| is_on(*d)).collect();
        let last = active.last().copied();
        let mut devices = active.iter().copied().peekable();
        // Lichtclips die het vorige device net startte: (noot, actie-index). Een Velocity direct
        // daarna kleurt ze om.
        let mut generated: Vec<(u8, usize)> = Vec::new();
        while let Some(d) = devices.next() {
            let previous = std::mem::take(&mut generated);
            // Een notenrack of notendevice vlak na lichtclips uit een lichtbestand bewerkt de noten
            // van die clips. Velocity alleen houdt de bestaande omkleuring (hieronder).
            let note_device = matches!(d.tag(), "MidiEffectGroupDevice" | "MidiNoteLength" | "MidiArpeggiator" | "MidiPitcher" | "MidiScale" | "MidiChord");
            if note_device && !previous.is_empty() && !cycle_next_rack && self.rack_on_light_clips(page, d, &previous) {
                generated = previous;
                route.drop_shaped();
                direct = false;
                continue;
            }
            match d.tag() {
                "MidiVelocity" if !previous.is_empty() => match self.velocity_fx(d).filter(|v| self.clips_exact(page, &previous, v)) {
                    Some(v) => {
                        for &(note, index) in &previous {
                            let clip = match self.bindings.get(&(page, note)).and_then(|b| b.press.get(index)) {
                                Some(&Action::StartLight { clip }) => clip,
                                _ => continue,
                            };
                            let copy = self.recolored_clip(clip, v, d.document_index());
                            if let Some(b) = self.bindings.get_mut(&(page, note)) {
                                b.press[index] = Action::StartLight { clip: copy };
                            }
                        }
                        self.shape_compiled.insert(d.document_index());
                        generated = previous;
                    }
                    None => direct = false,
                },
                "MidiVelocity" | "MidiNoteLength" | "MidiArpeggiator" if direct => {
                    // Een willekeurige aanslag vlak voor een Iris: de Iris leest alleen aan/uit, dus
                    // geen benadering nodig (anders zou de Velocity "benaderd" heten).
                    let random = d.tag() == "MidiVelocity" && self.device_value(d, "Random", 0.0).is_some_and(|r| r != 0.0);
                    if random && self.velocity_only_feeds_iris(d, devices.clone()) {
                        self.velocity_before_iris.insert(d.document_index());
                    } else if self.shape_route(d, &mut route) {
                        self.shape_compiled.insert(d.document_index());
                    } else if self.velocity_only_feeds_iris(d, devices.clone()) {
                        // De route blijft zoals hij is: de Iris erna leest alleen aan/uit.
                        self.velocity_before_iris.insert(d.document_index());
                    } else {
                        direct = false;
                        route.drop_shaped();
                    }
                }
                "MidiRandom" if !cycle_next_rack => {
                    if let Some(offsets) = alternate_offsets(d, &self.automated_targets)
                        && let Some(&rack) = devices.peek().filter(|next| next.tag() == "MidiEffectGroupDevice")
                        && Some(rack) == last
                        && self.light_alternate(page, rack, &route, direct, offsets)
                    {
                        self.alternate_compiled.insert(d.document_index());
                        route.drop_shaped();
                        break;
                    }
                    direct = false;
                    route.drop_shaped();
                }
                "MidiEffectGroupDevice" => {
                    let compiled_before = (!direct).then(|| self.shape_compiled.clone());
                    if !cycle_next_rack && let Some(output) = self.light_note_rack(d, &route) {
                        route = output;
                        // Zonder bekende route zijn aanslag en timing geen echte noten.
                        if let Some(compiled) = compiled_before {
                            route.drop_shaped();
                            self.shape_compiled = compiled;
                        }
                        continue;
                    }
                    if std::mem::take(&mut cycle_next_rack) && self.light_rack_cycle(page, d, &route, direct) {
                        direct = false;
                        route.drop_shaped();
                        continue;
                    }
                    // Gevormde noten uit de ketens gaan na het rack verder; de knoppen blijven.
                    let mut shaped = NoteRoute::new(0);
                    // Lichtclips die de ketens als laatste maken (lichtbestanden): hun noten komen
                    // uit het rack en kunnen door het volgende device bewerkt worden.
                    let mut made = Vec::new();
                    // Een Iris direct na dit rack (of, als dit rack als laatste staat, die van het
                    // rack eromheen) kleurt de noten die een Resonator aan het eind van een keten
                    // uitstuurt.
                    let following = devices.peek().copied();
                    let own_iris = following
                        .filter(|n| n.tag().starts_with("MxDevice") && kaskobi::identify(&device_name(*n)).kind == Kind::Iris)
                        .and_then(|n| Some(std::rc::Rc::new((n.document_index(), kaskobi::iris(n)?))));
                    let saved_iris = self.pending_iris.take();
                    let saved_used = std::mem::replace(&mut self.pending_iris_used, false);
                    self.pending_iris = match (&own_iris, following) {
                        (Some(i), _) => Some(i.clone()),
                        (None, None) => saved_iris.clone(),
                        _ => None,
                    };
                    self.enter_rack(d);
                    for b in branches(d).filter(|b| !branch_audible(*b)) {
                        self.inactive_devices.extend(b.subtree().map(|n| n.document_index()));
                    }
                    for b in branches(d).filter(|b| branch_audible(*b)) {
                        let inner_route = route.filter(range_mask(key_range(b))).filter_velocity(velocity_range(b));
                        if inner_route.keys().next().is_none() {
                            continue;
                        }
                        if let Some(inner) = branch_devices(b) {
                            shaped.merge(self.lights(page, inner, inner_route, direct));
                            made.extend(std::mem::take(&mut self.tail_generated));
                        }
                    }
                    self.leave_rack();
                    let used = std::mem::replace(&mut self.pending_iris_used, saved_used);
                    self.pending_iris = saved_iris;
                    match &own_iris {
                        // De Iris heeft de golf al gekleurd; niet nog eens als los device.
                        Some(i) if used => {
                            devices.next();
                            self.iris_compiled.insert(i.0);
                            self.iris_after_rack += 1;
                        }
                        None if used && following.is_none() => self.pending_iris_used = true,
                        _ => {}
                    }
                    route.drop_shaped();
                    route.merge(shaped);
                    direct = false;
                    generated = made;
                }
                t if t.starts_with("MxDevice") => {
                    let name = device_name(d);
                    let kind = kaskobi::identify(&name).kind;
                    let playable = || route.keys().filter(|&note| note_to_pad(note).is_some() && !(100..=107).contains(&note));
                    match kind {
                        Kind::MidiLauncher | Kind::MidiFire | Kind::Lightweight => {
                            // Lightweight start alleen op een noot-aan met aanslag 127 (`notein` →
                            // `sel 127` in beide lokale patchversies). Met een bekende route telt
                            // de aanslag die de keten ervoor maakte.
                            let filter = kind == Kind::Lightweight && direct;
                            let keys: Vec<u8> = playable().filter(|&note| !filter || route.notes[usize::from(note)].iter().any(|n| n.velocity == 127)).collect();
                            if filter && keys.iter().any(|&note| route.notes[usize::from(note)].iter().any(|n| n.velocity == 127 && !n.at_press())) {
                                self.flags.shaped_timing = true;
                            }
                            direct = false;
                            let clip = kaskobi::midi_light_file(d, &name, kind).and_then(|(file, settings)| self.light_file(d, file, settings));
                            if let Some(clip) = clip {
                                for note in keys {
                                    let b = self.binding(page, note);
                                    b.press.push(Action::StartLight { clip });
                                    generated.push((note, b.press.len() - 1));
                                }
                            }
                        }
                        Kind::MultiMidi if kaskobi::multi_midi_cycles(d) => {
                            direct = false;
                            let clips = self.multi_light_clips(d);
                            let action = match clips.as_slice() {
                                [] => None,
                                [clip] => Some(Action::StartLight { clip: *clip }),
                                _ => Some(Action::Cycle { variants: clips.iter().map(|&clip| vec![Action::StartLight { clip }]).collect() }),
                            };
                            if let Some(action) = action {
                                for note in playable() {
                                    self.binding(page, note).press.push(action.clone());
                                }
                            }
                        }
                        Kind::MultiLight3 => {
                            let mut keys = playable();
                            if direct
                                && let Some(note) = keys.next()
                                && keys.next().is_none()
                                && matches!(route.notes[usize::from(note)].as_slice(), [n] if n.at_press())
                                && let Some(action) = self.multi_light_v3(d)
                            {
                                self.binding(page, note).press.push(action);
                                self.multi_light_compiled.insert(d.document_index());
                            }
                            direct = false;
                        }
                        Kind::Twist if direct && route.at_press() => {
                            let keys: Vec<_> = playable().collect();
                            if !keys.is_empty()
                                && let Some(target) = self.twist_page(d)
                            {
                                for note in keys {
                                    let action = Action::SetPage { page: target, delay: Delay::None };
                                    let press = &mut self.binding(page, note).press;
                                    if !press.contains(&action) {
                                        press.push(action);
                                    }
                                }
                            }
                        }
                        Kind::Resonator => match resonator::Resonator::from_device(&name, d) {
                            Some(config) => {
                                // v1.0/v2.0 sturen noten uit; een Iris direct erna kleurt die (Virtual Riot, Vize).
                                let next_iris = config.feeds_iris().then(|| devices.peek().copied()).flatten().filter(|n| kaskobi::identify(&device_name(*n)).kind == Kind::Iris);
                                let iris = next_iris.and_then(|n| Some((n.document_index(), kaskobi::iris(n)?)));
                                // Laatste device in de keten: de noten gaan het rack uit, naar een
                                // Iris die direct na dat rack staat (Virtual Riot, pagina 7).
                                let outer_iris = (config.feeds_iris() && devices.peek().is_none()).then(|| self.pending_iris.clone()).flatten();
                                if next_iris.is_some() && iris.is_none() {
                                    // Onbekende Iris-instellingen: geen golf in een verkeerde kleur.
                                    self.flags.resonator = true;
                                } else {
                                    if let Some((index, _)) = &iris {
                                        devices.next();
                                        self.iris_compiled.insert(*index);
                                    }
                                    if outer_iris.is_some() {
                                        self.pending_iris_used = true;
                                    }
                                    let colors = iris.as_ref().map(|(i, s)| (*i, s)).or(outer_iris.as_deref().map(|(i, s)| (*i, s)));
                                    let keys: Vec<u8> = playable().collect();
                                    for note in keys {
                                        // Elke noot-aan start een golf op haar eigen tijdstip (een
                                        // Arpeggiator of Note Length ervoor: Virtual Riot, pagina 7).
                                        let starts = resonator_starts(&route.notes[usize::from(note)]);
                                        let mut counted = 0u128;
                                        for (pitch, at) in starts {
                                            // De aanslag telt alleen als de golf hem als kleur doorgeeft (v3.0/v3.0.1, `ColourMode` 0).
                                            let velocity = route.notes[usize::from(note)].iter().find(|n| n.pitch == pitch).map_or(127, |n| n.velocity.max(1));
                                            let clips = self.resonator_clips(config, colors, pitch, velocity, false);
                                            let first = counted & pitch_bit(i16::from(pitch)) == 0;
                                            if !clips.is_empty() && first {
                                                self.resonator_pads += 1;
                                            }
                                            counted |= pitch_bit(i16::from(pitch));
                                            for clip in clips {
                                                let clip = match at {
                                                    Some(beats) if beats > 0.0 => match self.delayed_clip(clip, beats) {
                                                        Some(later) => {
                                                            self.resonator_timed += 1;
                                                            later
                                                        }
                                                        None => {
                                                            self.resonator_untimed += 1;
                                                            clip
                                                        }
                                                    },
                                                    Some(_) => clip,
                                                    None => {
                                                        self.resonator_untimed += 1;
                                                        clip
                                                    }
                                                };
                                                let b = self.binding(page, note);
                                                b.press.push(Action::StartLight { clip });
                                                // Een Velocity na de Resonator kleurt de golf om.
                                                if config.sends_notes() && colors.is_none() {
                                                    generated.push((note, b.press.len() - 1));
                                                }
                                            }
                                            // v3.0/v3.0.1 met `Hold`: de uit-golf bij loslaten, als die iets aan de
                                            // lampjes doet (één keer per toonhoogte).
                                            if first {
                                                for clip in self.resonator_clips(config, None, pitch, velocity, true) {
                                                    self.binding(page, note).release.push(Action::StartLight { clip });
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            None => self.flags.resonator = true,
                        },
                        Kind::MultiEffect if kaskobi::multi_effect_cycles(d) => cycle_next_rack = true,
                        // MIDI-stand vóór een MIDI Effect Rack als laatste device (Squid Game): per
                        // druk de toonhoogte + 0, + 1 …, dus elke keer de volgende toetszone.
                        Kind::MultiEffect if !cycle_next_rack => {
                            if let Some(count) = kaskobi::multi_effect_midi_count(d)
                                && let Some(&rack) = devices.peek().filter(|next| next.tag() == "MidiEffectGroupDevice")
                                && Some(rack) == last
                                && self.light_alternate(page, rack, &route, false, 0..i16::from(count))
                            {
                                self.multi_compiled.insert(d.document_index());
                                route.drop_shaped();
                                break;
                            }
                            direct = false;
                        }
                        Kind::GridFilter => {
                            if let Some((pass, _)) = static_grid_filter(d, &self.automated_targets) {
                                route = route.filter(pass);
                            } else {
                                direct = false;
                            }
                        }
                        Kind::Iris => {
                            // Na de Iris: vaste notenbewerkingen, eventueel gevolgd door Depths-devices
                            // (die zetten de Iris-lichten daarna in hun laag).
                            let rest: Vec<Node<'_>> = devices.clone().collect();
                            let transforms: Vec<(u32, NoteTransform)> = rest.iter().map_while(|n| Some((n.document_index(), NoteTransform::read(*n, &self.automated_targets)?))).collect();
                            let depths_only = rest[transforms.len()..].iter().all(|n| kaskobi::identify(&device_name(*n)).kind == Kind::Depths);
                            if direct
                                && (route.at_press() || route.timed())
                                && depths_only
                                && let Some(program) = kaskobi::iris(d)
                            {
                                let mut output = route.clone();
                                for (_, transform) in &transforms {
                                    output.apply(transform);
                                }
                                let bpm = self.project.bpm.max(1.0);
                                let keys: Vec<u8> = playable().collect();
                                for note in keys {
                                    if self.project.lights.len() >= self.limits.max_light_clips {
                                        self.flags.iris = true;
                                        break;
                                    }
                                    if route.at_press() {
                                        let targets: Vec<u8> = notes_in(output.mask(note)).filter(|&pitch| note_to_pad(pitch).is_some()).collect();
                                        for pitch in targets {
                                            let clip = self.project.lights.len();
                                            self.project.lights.push(program.compile(format!("Iris {pitch}"), pitch, self.project.bpm));
                                            self.binding(page, note).press.push(Action::StartLight { clip });
                                            self.iris_clips.insert(clip);
                                            self.iris_compiled.insert(d.document_index());
                                        }
                                        continue;
                                    }
                                    // Noten met een eigen start en einde (Arpeggiator, Note Length): elke
                                    // noot-aan start de kleurreeks, zoals bij een Resonator ervoor.
                                    let ms = |m: Moment| match m {
                                        Moment::Press(beats) | Moment::Release(beats) => beats * 60_000.0 / bpm,
                                    };
                                    let marks: Vec<(u8, f64, u8)> = output.notes[usize::from(note)]
                                        .iter()
                                        .filter(|n| note_to_pad(n.pitch).is_some())
                                        .flat_map(|n| [(n.pitch, ms(n.start), n.velocity), (n.pitch, ms(n.end), 0)])
                                        .collect();
                                    if let Some(clip) = resonator::render(format!("Iris {note}"), marks, self.project.bpm, Some(&program)) {
                                        let index = self.project.lights.len();
                                        self.project.lights.push(clip);
                                        self.binding(page, note).press.push(Action::StartLight { clip: index });
                                        self.iris_clips.insert(index);
                                        self.iris_compiled.insert(d.document_index());
                                    }
                                }
                                if self.iris_compiled.contains(&d.document_index()) {
                                    self.note_transforms_compiled.extend(transforms.iter().map(|(index, _)| *index));
                                }
                                route.drop_shaped();
                                if transforms.len() == rest.len() {
                                    break;
                                }
                                // De notenbewerkingen zijn verwerkt; de Depths-devices volgen nog.
                                for _ in 0..transforms.len() {
                                    devices.next();
                                }
                                direct = false;
                            } else {
                                // Bijvoorbeeld een Iris ná een rack waarin Resonators hun golf als noten
                                // uitsturen (Virtual Riot, pagina 7): die kleuring volgt PadPlay niet.
                                self.flags.iris = true;
                                if self.iris_gaps.len() < 4 {
                                    let at = format!("pagina {}: {}", page + 1, place(d));
                                    if !self.iris_gaps.contains(&at) {
                                        self.iris_gaps.push(at);
                                    }
                                }
                                direct = false;
                            }
                        }
                        Kind::Depths if name.to_ascii_lowercase().contains("selector") => match kaskobi::depths_selector(d) {
                            Ok(Some(depth)) => {
                                self.layer_lights(page, &before, depth);
                                // De Selector stuurt de noten naar de Mixer, niet verder de keten in.
                                route = NoteRoute::new(0);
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
                        _ => direct = false,
                    }
                    if kind == Kind::Resonator {
                        direct = false;
                    }
                    // Lichtdevices nemen de binnenkomende noten op; ze komen niet verder. Top
                    // Lights zet alleen de bovenste rij om; padnoten 36–123 gaan ongewijzigd door
                    // (`split 36 123` in de patch).
                    let passes = matches!(kind, Kind::GridFilter | Kind::Depths | Kind::MultiEffect | Kind::TopLights | Kind::Twist) || is_top_lights(&name);
                    if !passes {
                        route.drop_shaped();
                    }
                }
                "MidiPitcher" | "MidiScale" | "MidiChord" if direct => {
                    if let Some(effect) = NoteTransform::read(d, &self.automated_targets) {
                        route.apply(&effect);
                        self.note_transforms_compiled.insert(d.document_index());
                    } else {
                        direct = false;
                        route.drop_shaped();
                    }
                }
                _ => {
                    direct = false;
                    route.drop_shaped();
                }
            }
        }
        // Lichtclips van het laatste device: een rack eromheen geeft ze door aan het volgende device.
        self.tail_generated = generated;
        route.shaped()
    }
}

/// Een paginagroep in opbouw: sporen met dezelfde eigen pagina-automatisering.
struct PageGroupBuild {
    names: Vec<String>,
    /// Startpagina en wissels (tellen nog niet verschoven naar de oorsprong van de tijdlijn).
    schedule: (usize, Vec<PageChange>),
    bindings: HashMap<(usize, u8), Binding>,
}

/// Automatisering van de ketenkiezer: doel-id, beginwaarde en de punten (tel, waarde).
struct ChainAutomation {
    id: String,
    initial: Option<f64>,
    points: Vec<(f64, f64)>,
}

/// Automatisering van de ketenkiezer van `rack` op `track`.
fn chain_automation(track: Node<'_>, rack: Node<'_>) -> Option<ChainAutomation> {
    [rack.child("ChainSelector"), selector_macro(rack)].into_iter().flatten().filter_map(|param| param_automation(track, param)).find(|automation| !automation.points.is_empty())
}

/// Automatisering van één parameter op `track`.
fn param_automation(track: Node<'_>, param: Node<'_>) -> Option<ChainAutomation> {
    let envs = track.path("AutomationEnvelopes/Envelopes");
    let id = param.path("AutomationTarget")?.attr("Id")?;
    let (initial, points) = envs
        .and_then(|envs| envs.children().find(|e| e.val("EnvelopeTarget/PointeeId") == Some(id)))
        .and_then(envelope_points)
        .or_else(|| param.path("ArrangerAutomation/Events").map(read_envelope_events))?;
    Some(ChainAutomation { id: id.into(), initial, points })
}

/// Automatiseringsdoelen die de ketenkiezer van `rack` bepalen: de kiezer zelf en, als hij aan
/// een macro gekoppeld is, die macro. Ableton bewaart zo'n koppeling als KeyMidi op kanaal 16 met
/// het macronummer (Senorita: macro "Page", waarden = pagina).
fn selector_ids(rack: Node<'_>) -> Vec<String> {
    [rack.child("ChainSelector"), selector_macro(rack)].into_iter().flatten().filter_map(|p| p.path("AutomationTarget").and_then(|n| n.attr("Id")).map(str::to_string)).collect()
}

/// Het rack waar `rack` in zit (het dichtstbijzijnde rack erboven).
fn enclosing_rack(rack: Node<'_>) -> Option<Node<'_>> {
    let mut up = rack.parent();
    while let Some(n) = up {
        if n.tag().ends_with("GroupDevice") {
            return Some(n);
        }
        up = n.parent();
    }
    None
}

/// Hangt de ketenkiezer van `rack` (via zijn eigen macro en macro's van racks erboven) aan macro
/// `m` van het rack met document-index `outer`? Ableton bewaart een koppeling aan een macro als
/// KeyMidi op kanaal 16: bij de kiezer naar een macro van het rack zelf, bij een macro naar een
/// macro van het rack erboven.
fn selector_reaches_macro(rack: Node<'_>, outer: u32, m: usize) -> bool {
    let Some(mut param) = selector_macro(rack) else { return false };
    let mut owner = rack;
    for _ in 0..8 {
        let Some(index) = param.val_i64("KeyMidi/NoteOrController").filter(|_| param.val_i64("KeyMidi/Channel") == Some(16) && param.val_bool("KeyMidi/IsNote") != Some(true)) else {
            return false;
        };
        let Some(up) = enclosing_rack(owner) else { return false };
        if up.document_index() == outer {
            return usize::try_from(index).ok() == Some(m);
        }
        let Some(next) = up.child(&format!("MacroControls.{index}")) else { return false };
        param = next;
        owner = up;
    }
    false
}

/// Een macro van een Drum Rack die in de pads de ketenkiezers bepaalt en ook echt wisselt
/// (automatisering of knoppen): (macro, aantal pagina's). Elke kiezerwaarde 0..n is een pagina.
fn drum_page_macro(drum: Node<'_>, envelopes: &HashMap<String, Envelope>, max_pages: usize) -> Option<(usize, usize)> {
    let racks: Vec<Node<'_>> = drum.subtree().filter(|d| d.tag() == "InstrumentGroupDevice").collect();
    (0..16).find_map(|m| {
        let macro_param = drum.child(&format!("MacroControls.{m}"))?;
        let automated = macro_param.path("AutomationTarget").and_then(|n| n.attr("Id")).is_some_and(|id| envelopes.contains_key(id));
        let buttons = macro_param.val_bool("KeyMidi/IsNote") == Some(true);
        if !automated && !buttons {
            return None;
        }
        let paged: Vec<&Node<'_>> = racks.iter().filter(|r| selector_reaches_macro(**r, drum.document_index(), m)).collect();
        if paged.is_empty() {
            return None;
        }
        let top = paged.iter().flat_map(|r| branches(**r).filter_map(selector)).map(|(_, hi)| hi).max()?;
        let pages = usize::try_from(top).ok()?.saturating_add(1).clamp(2, max_pages.max(2));
        Some((m, pages))
    })
}

fn selector_macro(rack: Node<'_>) -> Option<Node<'_>> {
    (rack.val_i64("ChainSelector/KeyMidi/Channel") == Some(16))
        .then(|| rack.val_i64("ChainSelector/KeyMidi/NoteOrController"))
        .flatten()
        .filter(|m| (0..16).contains(m))
        .and_then(|m| rack.child(&format!("MacroControls.{m}")))
}

/// Multi Reset-devices in een rackketen met één vaste toets: (device, toets). Een Drum Rack-pad
/// luistert op zijn ontvangende noot, een keten van een Instrument Rack op zijn toetsbereik.
fn multi_reset_notes(devs: Node<'_>) -> Vec<(u32, u8)> {
    let mut out = Vec::new();
    for rack in devs.children().filter(|d| d.tag().ends_with("GroupDevice")) {
        for b in branches(rack) {
            let Some(inner) = branch_devices(b) else { continue };
            let note = match b.val_i64("BranchInfo/ReceivingNote") {
                Some(rn) if b.tag() == "DrumBranch" => u8::try_from(128 - rn).ok().filter(|n| *n <= 127),
                _ => Some(key_range(b)).filter(|(lo, hi)| lo == hi).map(|(lo, _)| lo),
            };
            if let Some(note) = note {
                for d in inner.children().filter(|d| d.tag().starts_with("MxDevice") && kaskobi::identify(&device_name(*d)).kind == Kind::MultiReset) {
                    out.push((d.document_index(), note));
                }
            }
            out.extend(multi_reset_notes(inner));
        }
    }
    out
}

fn legacy_page_buttons(rack: Node<'_>, pages: usize) -> Option<Vec<PageButton>> {
    let parameter = selector_macro(rack)?;
    let first = parameter.val_i64("KeyMidi/LowerRangeNote")?;
    let last = parameter.val_i64("KeyMidi/UpperRangeNote")?;
    let min = parameter.val_i64("MidiControllerRange/Min")?;
    let max = parameter.val_i64("MidiControllerRange/Max")?;
    if parameter.val_bool("KeyMidi/IsNote") != Some(true)
        || !(100..=107).contains(&first)
        || !(first..=107).contains(&last)
        || !(0..pages as i64).contains(&min)
        || max <= min
        || first == last
        || last - first != max - min
    {
        return None;
    }
    let values = page_branches(rack, pages);
    let has = |page: i64| values.iter().any(|(i, _)| *i == page as usize);
    // Knoppen voor waarden zonder eigen keten (Alone: 8 knoppen, 6 pagina's) vallen weg; de rest
    // moet een aaneengesloten reeks vanaf de eerste waarde zijn.
    let known = (min..=max).take_while(|&p| has(p)).count() as i64;
    if known < 2 || (min + known..=max).any(has) {
        return None;
    }
    Some((first..=last).zip(min..=max).filter(|&(_, page)| has(page)).map(|(note, page)| PageButton { note: note as u8, page: page as usize }).collect())
}

/// Beginwaarde (punt vóór tel 0) en punten (tel, waarde) van een automatiseringslijn.
type Envelope = (Option<f64>, Vec<(f64, f64)>);

/// Automatisering van het mastertempo: de envelope van de master of (oudere Sets) de events in
/// het Tempo-element zelf.
fn tempo_automation(master: Node<'_>, tempo: Node<'_>) -> Option<Envelope> {
    let id = tempo.path("AutomationTarget").and_then(|n| n.attr("Id"));
    let env = id.and_then(|id| master.path("AutomationEnvelopes/Envelopes").and_then(|envs| envs.children().find(|e| e.val("EnvelopeTarget/PointeeId") == Some(id))));
    env.and_then(envelope_points).or_else(|| tempo.path("ArrangerAutomation/Events").map(read_envelope_events)).filter(|(_, points)| !points.is_empty())
}

/// Tempopunten op de tellen van de tijdlijn (verschoven met `origin`); leeg als het tempo
/// nergens verandert.
fn tempo_points((initial, points): &Envelope, origin: f64) -> Vec<TempoPoint> {
    let mut out: Vec<TempoPoint> = initial.map(|bpm| TempoPoint { beat: -origin, bpm }).into_iter().collect();
    out.extend(points.iter().map(|&(beat, bpm)| TempoPoint { beat: beat - origin, bpm }));
    if TempoMap::new(&out, 120.0).varies() { out } else { Vec::new() }
}

fn envelope_points(env: Node<'_>) -> Option<Envelope> {
    Some(read_envelope_events(env.path("Automation/Events")?))
}

fn read_envelope_events(events: Node<'_>) -> Envelope {
    let mut initial = None;
    let mut points = Vec::new();
    for e in events.children() {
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
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    (initial, points)
}

/// Paginawissels uit ketenkiezer-automatisering (alleen echte wissels, in tijdsvolgorde).
/// Paginawissels uit de paginaknoppen die de tutorial drukt (tellen vóór het verschuiven naar
/// `origin`). Begint op pagina 1; dezelfde pagina twee keer achter elkaar telt één keer.
fn tutorial_page_changes(tutorial: &[TimelineNote], buttons: &[PageButton], origin: f64) -> (usize, Vec<PageChange>) {
    let mut notes: Vec<&TimelineNote> = tutorial.iter().filter(|n| buttons.iter().any(|b| b.note == n.note)).collect();
    notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut cur = 0usize;
    let mut out = Vec::new();
    for n in notes {
        let Some(page) = buttons.iter().find(|b| b.note == n.note).map(|b| b.page) else { continue };
        if page != cur {
            out.push(PageChange { beat: (n.beat - origin).max(0.0), page });
            cur = page;
        }
    }
    (0, out)
}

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
        anyhow::bail!(t!("dit is geen Ableton Live Set", "this is not an Ableton Live Set"));
    }
    let creator = root.attr("Creator").unwrap_or("Ableton Live").to_string();
    let Some(live) = root.child("LiveSet") else { anyhow::bail!(t!("de Live Set is leeg", "the Live Set is empty")) };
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
        other_controller_tracks: 0,
        lights_flash_pulse: 0,
        midiext_shifted: 0,
        midiext_other: 0,
        resonator_clips: HashMap::new(),
        resonator_pads: 0,
        iris_clips: Default::default(),
        iris_compiled: Default::default(),
        alternate_compiled: Default::default(),
        note_transforms_compiled: Default::default(),
        automated_targets: Default::default(),
        layered: HashMap::new(),
        flags: Flags::default(),
        eq_stack: Vec::new(),
        reverb_stack: Vec::new(),
        reverb_compiled: HashSet::new(),
        nested_drums: 0,
        filter_compiled: HashSet::new(),
        fx_stack: Vec::new(),
        track_fx: Vec::new(),
        timeline_fx: HashMap::new(),
        fx_place: HashMap::new(),
        returns: Vec::new(),
        sends_pre: Vec::new(),
        sends_compiled: HashSet::new(),
        sends_skipped: 0,
        volume_followed: HashSet::new(),
        all_notes_pads: 0,
        envelopes: HashMap::new(),
        selected_automations: HashMap::new(),
        select_pads: 0,
        select_failed: 0,
        cycled_automations: Default::default(),
        macro_stack: Vec::new(),
        shape_compiled: HashSet::new(),
        velocity_before_iris: HashSet::new(),
        shaped_clips: Default::default(),
        shaped_cache: HashMap::new(),
        shaped_pads: 0,
        recolored: HashMap::new(),
        racked: HashMap::new(),
        tail_generated: Vec::new(),
        racked_pads: 0,
        delayed_clips: HashMap::new(),
        resonator_timed: 0,
        resonator_untimed: 0,
        racked_unplaced: (0, std::collections::BTreeSet::new()),
        inactive_devices: HashSet::new(),
        multi_light_compiled: HashSet::new(),
        audio_lengths_compiled: HashSet::new(),
        iris_gaps: Vec::new(),
        pending_iris: None,
        pending_iris_used: false,
        iris_after_rack: 0,
        twist_pages: Vec::new(),
        page_macro: None,
        twist_compiled: HashSet::new(),
        multi_compiled: HashSet::new(),
        audio_pitch_compiled: HashSet::new(),
        tempo_changers_compiled: HashSet::new(),
        apollo_merged: None,
    };
    let master = live.child("MasterTrack").or_else(|| live.child("MainTrack"));
    let tempo = master.and_then(|m| m.find("Tempo"));
    b.project.bpm = tempo.and_then(|t| t.val_f64("Manual")).filter(|t| (20.0..=999.0).contains(t)).unwrap_or(120.0).clamp(20.0, 400.0);
    // Tempowissels in het arrangement (ook die een Tempo Changer-device schrijft); tellen nog niet
    // verschoven naar de oorsprong van de tijdlijn.
    let tempo_envelope = master.zip(tempo).and_then(|(m, t)| tempo_automation(m, t));
    // Met tempowissels geldt bij vrij spelen (en dus voor lichtclips en tijden in ms) het tempo
    // aan het begin van het arrangement; de handmatige waarde in de Set is het tempo waar de
    // afspeelkop bij het opslaan stond. Vóór de rest van de import: lichtclips in ms worden met
    // dit tempo naar tikken omgerekend.
    let saved_bpm = b.project.bpm;
    if let Some(e) = &tempo_envelope {
        let points = tempo_points(e, 0.0);
        if !points.is_empty() {
            b.project.bpm = TempoMap::new(&points, saved_bpm).bpm_at(0.0).clamp(20.0, 400.0);
        }
    }
    let tracks: Vec<Node<'_>> = live.child("Tracks").map(|t| t.children().collect()).unwrap_or_default();
    b.automated_targets = tracks
        .iter()
        .filter_map(|t| t.path("AutomationEnvelopes/Envelopes"))
        .flat_map(|envelopes| envelopes.children())
        .filter_map(|e| e.val("EnvelopeTarget/PointeeId"))
        .map(str::to_string)
        .collect();
    // Returnsporen (in de volgorde van de sends) en per return of de sends vóór de fader komen.
    b.returns = return_buses(&tracks, b.project.bpm, &b.automated_targets);
    b.sends_pre = live.path("SendsPre").map(|s| s.children().map(|c| c.attr("Value") == Some("true")).collect()).unwrap_or_default();
    // Hoogste send per return over alle sporen: een return zonder hoorbare send klinkt niet.
    let mut return_levels = vec![0.0f32; b.returns.len()];
    for t in &tracks {
        for (i, level) in audible_sends(*t) {
            if let Some(m) = return_levels.get_mut(i) {
                *m = m.max(level);
            }
        }
    }
    // Sends van een return naar een andere return volgt PadPlay niet.
    b.sends_skipped += tracks.iter().filter(|t| t.tag() == "ReturnTrack").map(|t| audible_sends(*t).len()).sum::<usize>();
    let return_tracks: Vec<Node<'_>> = tracks.iter().copied().filter(|t| t.tag() == "ReturnTrack").collect();

    // ---- Devices in het hele project (rapport) ----
    let mut manager: Option<String> = None;
    let mut iris_devices = Vec::new();
    let mut random_devices = Vec::new();
    let mut note_devices = Vec::new();
    let mut shape_devices: Vec<(u32, String, &'static str)> = Vec::new();
    let mut multi_light_devices = Vec::new();
    let mut twist_devices = Vec::new();
    let mut reverb_devices: Vec<(u32, String, bool)> = Vec::new();
    let mut filter_devices: Vec<(u32, String)> = Vec::new();
    let mut multi_devices: Vec<(u32, String)> = Vec::new();
    let mut multi_effect_midi_devices: Vec<(u32, String)> = Vec::new();
    let mut compressor_devices: Vec<(u32, String)> = Vec::new();
    let mut bus_compressors: Vec<u32> = Vec::new();
    // Velocity-devices die elke noot op aanslag 127 zetten.
    let mut full_velocity: HashSet<u32> = HashSet::new();
    // Velocity-devices: (index, Random ≠ 0, Drive of Compand ≠ 0) voor het rapport.
    let mut velocity_extras: Vec<(u32, bool, bool)> = Vec::new();
    let mut multi_reset_devices: Vec<(u32, String, bool)> = Vec::new();
    // Tempo Changers: (documentindex, naam, aan).
    let mut tempo_changers: Vec<(u32, String, bool)> = Vec::new();
    // (naam in het rapport, extra uitleg).
    let mut apollo_connectors: Vec<(String, String)> = Vec::new();
    // Delay/Simple Delay en Saturator buiten returns, en audio-effecten op returns met hoorbare
    // sends (return-index erbij): pas na het bouwen van de klanken te melden.
    let mut delay_devices: Vec<(u32, String)> = Vec::new();
    let mut saturator_devices: Vec<(u32, String)> = Vec::new();
    let mut return_devices: Vec<(u32, String, usize)> = Vec::new();
    // Plek van een device (via documentindex) voor de rapportregels die niet volledig werken.
    let anchor = tracks.first().copied();
    let at = move |index: u32| anchor.map(|a| place_of(a, index)).unwrap_or_default();
    let named = |want: &str| tracks.iter().copied().find(|t| name_of(*t).eq_ignore_ascii_case(want));
    let has_drums = |t: Node<'_>| track_devices(t).is_some_and(|d| d.descendants("DrumGroupDevice").next().is_some());
    let audio_track = named("Audio Channel").filter(|t| has_drums(*t)).or_else(|| tracks.iter().copied().find(|t| has_drums(*t)));
    let elsewhere = other_controller_tracks(&tracks, audio_track);
    b.other_controller_tracks = elsewhere.len();
    // (spoor, aantal devices, MIDI-ingang als die anders is dan die van de hoofdlichten).
    let mut elsewhere_devices: Vec<(String, usize, Option<String>)> = Vec::new();
    // Zonder Apollo Connector: een MIDI-spoor dat de noten naar een externe poort stuurt terwijl er
    // een Apollo-project naast de Set staat (Worry!: "1-MIDI" → "Launchpad Open 2"). Apollo Studio
    // maakt daar de lichten van.
    let has_approj = resolver.by_name.keys().any(|k| k.ends_with(".approj"));
    let apollo_routes: Vec<(Node<'_>, String)> = if has_approj {
        tracks
            .iter()
            .copied()
            .filter(|t| t.tag() == "MidiTrack" && !elsewhere.iter().any(|(o, _)| o == t))
            .filter(|t| track_devices(*t).is_none_or(|d| !has_light_source(d)))
            .filter_map(|t| {
                let route = midi_route(t, "DeviceChain/MidiOutputRouting/Target")?;
                let port = route.rsplit_once('/').map_or(route, |(d, _)| d);
                port.starts_with("MidiOut/External").then(|| (t, port.trim_start_matches("MidiOut/External.Dev:").to_string()))
            })
            .collect()
    } else {
        Vec::new()
    };
    for t in &tracks {
        let Some(devs) = track_devices(*t) else { continue };
        if let Some((_, port)) = apollo_routes.iter().find(|(o, _)| o == t) {
            let mut names = Vec::new();
            walk(devs, &mut |d| names.push(device_name(d)));
            let extra = if names.is_empty() {
                String::new()
            } else {
                format!("; devices op dit spoor ({}) bewerken alleen wat naar Apollo gaat, Apollo's lichten zijn per toets doorgerekend", names.join(", "))
            };
            apollo_connectors.push((format!("Apollo-route (spoor {} naar {port})", name_of(*t)), extra));
            continue;
        }
        // Gemeld zodra bekend is of de lichtset gelukt is (bij het afronden).
        if elsewhere.iter().any(|(o, _)| o == t) {
            let mut count = 0;
            walk(devs, &mut |_| count += 1);
            let main_input = light_tracks(&tracks, audio_track).first().and_then(|(m, _)| midi_route(*m, "DeviceChain/MidiInputRouting/Target"));
            let input = midi_route(*t, "DeviceChain/MidiInputRouting/Target").filter(|i| main_input.is_some_and(|m| m != *i)).map(|i| {
                let device = i.rsplit_once('/').map_or(i, |(d, _)| d);
                device.trim_start_matches("MidiIn/External.Dev:").to_string()
            });
            elsewhere_devices.push((name_of(*t), count, input));
            continue;
        }
        let on_tutorial = is_tutorial(*t);
        walk(devs, &mut |d| {
            let name = device_name(d);
            if d.tag() == "MidiRandom" {
                if is_on(d) {
                    random_devices.push((d.document_index(), name));
                }
                return;
            }
            if matches!(d.tag(), "MidiPitcher" | "MidiScale" | "MidiChord") {
                if is_on(d) {
                    let neutral = d.tag() == "MidiPitcher"
                        && pitcher_passes_through(d)
                        && d.val_bool("UseCurrentScale/Manual") != Some(true)
                        && !d.children().any(|p| parameter_changes(p, &b.automated_targets));
                    note_devices.push((d.document_index(), name, neutral));
                }
                return;
            }
            if d.tag().starts_with("MxDevice") {
                match kaskobi::identify(&name).kind {
                    Kind::Multi => {
                        if is_on(d) {
                            multi_devices.push((d.document_index(), name));
                        } else {
                            b.project.report.device(&name, Support::NotNeeded, "device staat uit");
                        }
                        return;
                    }
                    Kind::MultiReset => {
                        multi_reset_devices.push((d.document_index(), name, is_on(d)));
                        return;
                    }
                    Kind::MultiEffect if kaskobi::multi_effect_midi_count(d).is_some() => {
                        if is_on(d) {
                            multi_effect_midi_devices.push((d.document_index(), name));
                        } else {
                            b.project.report.device(&name, Support::NotNeeded, "device staat uit");
                        }
                        return;
                    }
                    Kind::ApolloConnector => {
                        apollo_connectors.push((name, String::new()));
                        return;
                    }
                    _ => {}
                }
                if name.starts_with("Tempo Changer") {
                    // Gemeld zodra de knoppen gebouwd zijn: dan is bekend of een druk het tempo zet.
                    tempo_changers.push((d.document_index(), name, is_on(d)));
                    return;
                }
                let a = kaskobi::adapter(d, &name);
                if a.kind == Kind::Twist && is_on(d) {
                    twist_devices.push((d.document_index(), name));
                    return;
                }
                if a.kind == Kind::MultiLight3 && is_on(d) {
                    multi_light_devices.push((d.document_index(), name));
                    return;
                }
                if a.kind == Kind::GridFilter {
                    let (support, note) = match static_grid_filter(d, &b.automated_targets) {
                        Some((_, _)) if !is_on(d) => (Support::NotNeeded, "device staat uit"),
                        Some((_, true)) => (Support::Approximated, "vaste Toggle-stand stuurt geen MIDI-noten door; de matrix bewerken en daarna naar Filter wisselen blijft open"),
                        Some((_, false)) => (Support::Native, "opgeslagen matrix bepaalt welke noten verdergaan; Filter-stand"),
                        None => (Support::Unsupported, "onbekende matrix of geautomatiseerde Grid Filter-stand"),
                    };
                    b.project.report.device(&name, support, note);
                    return;
                }
                if a.kind == Kind::ProjectControl {
                    if d.child("On").is_some_and(|p| parameter_changes(p, &b.automated_targets)) {
                        b.project.report.device(&name, Support::Unsupported, "geautomatiseerde aan-schakelaar van Project Control wordt niet gevolgd");
                    } else if !is_on(d) {
                        b.project.report.device(&name, Support::NotNeeded, "device staat uit");
                    } else if !devs.children().any(|top| top == d) {
                        b.project.report.device(&name, Support::Unsupported, "Project Control in een rack kan niet projectbreed worden gerouteerd");
                    } else {
                        let (mut controls, mut support, mut note) = kaskobi::project_controls(d, b.project.bpm);
                        let automated = d.subtree().any(|p| {
                            p.tag().starts_with("MxD")
                                && (support == Support::NotNeeded || p.val("Name").is_some_and(kaskobi::project_control_action_parameter))
                                && p.child("Timeable").is_some_and(|t| parameter_changes(t, &b.automated_targets))
                        });
                        if automated {
                            controls.clear();
                            support = Support::Unsupported;
                            note = "geautomatiseerde Project Control-instellingen worden niet gevolgd".to_string();
                        }
                        b.project.controls.extend(controls);
                        b.project.report.device(&name, support, &note);
                    }
                    return;
                }
                if a.kind == Kind::Iris {
                    if is_on(d) {
                        iris_devices.push((d.document_index(), name));
                    }
                    return;
                }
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
                // Resonator met bekende instellingen wordt nagebootst; per profiel een eigen regel,
                // zodat niet-nagebootste exemplaren apart in het rapport blijven staan.
                if a.kind == Kind::Resonator
                    && let Err(reason) = resonator::Resonator::read(&name, d)
                {
                    let note = format!("{}: {reason}", a.note);
                    b.project.report.device_at(&name, Support::Unsupported, &note, place(d));
                    return;
                }
                if a.kind == Kind::Resonator
                    && let Some(config) = resonator::Resonator::from_device(&name, d)
                {
                    use resonator::Resonator;
                    let (label, note) = match config {
                        Resonator::V30(g) => (
                            g.shape_label(),
                            "richtingen, ruit, vierkant en cirkel met de opgeslagen kleuren, tijden en NoteOnLoop (zelfde patch als v3.0.1, statisch afgeleid); vergeleken met de Ableton-opnames van xenogenesis: zelfde kleuren, starttijden en herhaling, het laatste uit ongeveer 22 ms later zoals gemeten",
                        ),
                        Resonator::V301(g) if g.loop_label() == "herhalend" => (
                            "herhalend",
                            "richtingen, ruit en cirkel met opgeslagen palet en tijden; de hele golf herhaalt zolang de pad wordt vastgehouden (NoteOnLoop) en bij loslaten dooft de uit-golf (NoteOffStyle) elk lampje aan het eind van zijn ronde (statisch uit de patch afgeleid); niet gemeten in Ableton",
                        ),
                        Resonator::V301(g) if g.loop_label() == "herhalend, tijd" => (
                            "herhalend, tijd",
                            "richtingen, ruit en cirkel met opgeslagen palet en tijden; elk lampje herhaalt zijn kleurreeks tot de uit-golf (NoteOffStyle) na de makenote-tijd het bereikt (statisch uit de patch afgeleid); niet gemeten in Ableton",
                        ),
                        Resonator::V2(_) => (
                            "lijnen",
                            "losse richtingen met opgeslagen stappen, vertraging en kleurverloop (Gradients, statisch uit de patch afgeleid), of de kleurreeks van een Iris erna; niet gemeten in Ableton",
                        ),
                        Resonator::V1(_) => (
                            "golf",
                            "lijnen, vierkant en ruit met opgeslagen vertraging, lengte en randknoppen (statisch uit de patch afgeleid); aanslag 127, of de kleurreeks van een Iris erna; niet gemeten in Ableton",
                        ),
                        Resonator::V301(_) => (
                            "eenmalig",
                            "richtingen, ruit en cirkel, naar buiten of naar binnen, met opgeslagen palet en tijden (statisch uit de patch afgeleid); zonder NoteOnLoop verandert de uit-golf na een noot-uit niets aan de lampjes; niet gemeten in Ableton",
                        ),
                    };
                    // Bijzondere standen (vierkant, randknoppen, aanslag als kleur …) in de uitleg,
                    // zodat de naam in het rapport per vorm gelijk blijft.
                    let extras = match config {
                        Resonator::V30(g) | Resonator::V301(g) => g.extras(),
                        _ => Vec::new(),
                    };
                    let note = if extras.is_empty() { note.to_string() } else { format!("{note}; ook: {}", extras.join(", ")) };
                    b.project.report.device(&format!("{name} ({label})"), Support::Approximated, &note);
                    return;
                }
                if matches!(a.support, Support::Unsupported | Support::Unknown) {
                    b.project.report.device_at(&name, a.support, a.note, place(d));
                } else {
                    b.project.report.device(&name, a.support, a.note);
                }
            } else {
                // Velocity en Note Length worden na de lichtketens gemeld: dan is bekend of ze daar
                // zijn nagebootst. Velocity op het tutorialspoor is de gidskleur (hieronder).
                let tutorial_velocity = on_tutorial && d.tag() == "MidiVelocity" && velocity_fixed(d).is_some();
                if matches!(d.tag(), "MidiVelocity" | "MidiNoteLength" | "MidiArpeggiator") && !tutorial_velocity {
                    let tag = match d.tag() {
                        "MidiVelocity" => "MidiVelocity",
                        "MidiArpeggiator" => "MidiArpeggiator",
                        _ => "MidiNoteLength",
                    };
                    if tag == "MidiVelocity" && velocity_fixed(d) == Some(127) {
                        full_velocity.insert(d.document_index());
                    }
                    if tag == "MidiVelocity" {
                        let set = |name: &str| d.val_f64(&format!("{name}/Manual")).is_some_and(|v| v != 0.0);
                        velocity_extras.push((d.document_index(), set("Random"), set("Drive") || set("Compand")));
                    }
                    shape_devices.push((d.document_index(), name, tag));
                    return;
                }
                // Audio-effecten op een returnspoor: alle sends ernaartoe op −60 dB of lager (Ableton's
                // standaard is −70 dB) = niet hoorbaar; anders na het bouwen van de klanken melden.
                if t.tag() == "ReturnTrack" && is_on(d) && AUDIO_FX_TAGS.contains(&d.tag()) {
                    let ri = return_tracks.iter().position(|r| r == t).unwrap_or(usize::MAX);
                    if return_levels.get(ri).is_none_or(|l| *l < 0.001) {
                        b.project.report.device(&format!("{name} (return)"), Support::NotNeeded, "staat op een returnspoor en alle sends staan op −60 dB of lager; in Ableton niet hoorbaar");
                    } else {
                        return_devices.push((d.document_index(), name, ri));
                    }
                    return;
                }
                let (support, note) = match d.tag() {
                    "OriginalSimpler" => (Support::Native, "klank per pad"),
                    // Uitgeschakelde Utility, Limiter of EQ: de klank gaat er ongewijzigd doorheen.
                    "StereoGain" | "Limiter" | "Eq8" if !is_on(d) => {
                        b.project.report.device(&format!("{name} (uit)"), Support::NotNeeded, "staat uit; doet in Ableton niets");
                        return;
                    }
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
                    "Delay" | "CrossDelay" if is_on(d) => {
                        delay_devices.push((d.document_index(), name));
                        return;
                    }
                    "Saturator" if is_on(d) => {
                        saturator_devices.push((d.document_index(), name));
                        return;
                    }
                    "Reverb" if is_on(d) => {
                        reverb_devices.push((d.document_index(), name, devs.children().any(|top| top == d)));
                        return;
                    }
                    "AutoFilter" if is_on(d) => {
                        filter_devices.push((d.document_index(), name));
                        return;
                    }
                    "Compressor2" if is_on(d) => {
                        compressor_devices.push((d.document_index(), name));
                        return;
                    }
                    // Audio-effecten die uit staan doen in Ableton niets.
                    "AutoFilter" | "Compressor2" | "GlueCompressor" | "Reverb" | "Delay" | "CrossDelay" | "Saturator" | "Chorus2" | "PhaserNew" | "AutoPan" | "Redux2" | "Overdrive" | "Gate"
                    | "MultibandDynamics" | "PingPongDelay" | "FilterDelay" | "Echo"
                        if !is_on(d) =>
                    {
                        b.project.report.device(&format!("{name} (uit)"), Support::NotNeeded, "staat uit; doet in Ableton niets");
                        return;
                    }
                    // Overige audio-effecten: met de reden waarom ze niet vooraf in de klank kunnen.
                    "GlueCompressor" | "MultibandDynamics" => (
                        Support::Unsupported,
                        "dynamiek op de som van het spoor (niet lineair); per klank vooraf rekenen klopt niet bij overlappende klanken, en de parameters zijn in geen set van het corpus gecontroleerd",
                    ),
                    "Gate" => (Support::Unsupported, "gate op de som van het spoor (niet lineair, hangt af van alle klanken samen); niet nagebootst"),
                    "Chorus2" | "PhaserNew" | "AutoPan" => {
                        (Support::Unsupported, "LFO-modulatie die in Ableton met de tijd doorloopt; vooraf per klank rekenen zou elke druk dezelfde fase geven; niet nagebootst")
                    }
                    "Redux2" | "Overdrive" => (Support::Unsupported, "vervorming of bitreductie; de parameters zijn in geen set van het corpus gecontroleerd; niet nagebootst"),
                    "PingPongDelay" | "FilterDelay" | "Echo" => {
                        (Support::Unsupported, "deze delay heeft een andere parameterindeling dan Delay/Simple Delay en is in het corpus niet gecontroleerd; niet nagebootst")
                    }
                    // Op het tutorialspoor met één vaste uitkomst: dat is de gidskleur van de tutorial.
                    "MidiVelocity" if on_tutorial && velocity_fixed(d).is_some() => {
                        b.flags.guide_velocity = velocity_fixed(d);
                        (Support::Native, "vaste aanslag op het tutorialspoor: gebruikt als gidskleur")
                    }
                    _ => (Support::Unsupported, "Ableton-effect wordt niet nagebootst"),
                };
                if d.tag() == "Limiter" {
                    b.flags.limiter = true;
                }
                if matches!(support, Support::Unsupported | Support::Unknown) {
                    b.project.report.device_at(&name, support, note, place(d));
                } else {
                    b.project.report.device(&name, support, note);
                }
            }
        });
    }

    // ---- Audio: pagina-rack of één Drum Rack ----
    let mut page_names: Vec<(usize, String)> = Vec::new();
    // Ketenkiezers die PadPlay zelf volgt (hun automatisering = paginawissels).
    let mut page_racks: Vec<(Node<'_>, Node<'_>)> = Vec::new();
    // Macro's van een Drum Rack die de pagina kiezen (spoor, macro).
    let mut page_macros: Vec<(Node<'_>, Node<'_>)> = Vec::new();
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
        let (stages, limiters, compressors) = bus_chain(&chain, &b.automated_targets);
        b.flags.bus_compressors = compressors.len();
        bus_compressors = compressors;
        b.project.bus = stages;
        b.flags.bus_limiters = limiters;
        // EQ, vaste filters en galm op het spoor zelf gelden voor elke pad (buitenste laag).
        let (track_eq, track_reverb, mut track_fx) = b.track_effects(t);
        b.eq_stack = track_eq;
        b.reverb_stack = track_reverb;
        // Daarna: Delay/Saturator op het spoor, de effecten van de groepen en de sends.
        track_fx.extend(b.outer_fx(t, &tracks, true));
        b.track_fx = track_fx;
        let gain = 1.0;
        let paged = devs.children().find(|d| d.tag() == "InstrumentGroupDevice" && branches(*d).any(|br| branch_devices(br).is_some_and(|x| contains_tag(x, "DrumGroupDevice"))));
        if let Some(rack) = paged {
            if rack.val_i64("ChainSelector/KeyMidi/NoteOrController") == Some(0)
                && let Some(pages) = legacy_page_buttons(rack, limits.max_pages)
            {
                b.twist_pages = pages;
            }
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
            match drum_page_macro(drum, &b.envelopes, limits.max_pages) {
                // Een macro van de Drum Rack kiest in elke pad de keten: elke waarde is een pagina.
                Some((m, pages)) => {
                    for page in 1..pages {
                        if !page_names.iter().any(|(p, _)| *p == page) {
                            page_names.push((page, String::new()));
                        }
                    }
                    for page in 0..pages {
                        b.page_macro = Some((drum.document_index(), m, page));
                        b.drum_rack(page, drum, gain);
                    }
                    b.page_macro = None;
                    page_macros.extend(drum.child(&format!("MacroControls.{m}")).map(|p| (t, p)));
                    b.project.report.device("Drum Rack (macro = pagina)", Support::Native, "een macro van de Drum Rack kiest de keten in elke pad; elke waarde is een pagina");
                }
                None => b.drum_rack(0, drum, gain),
            }
        }
        b.eq_stack.clear();
        b.reverb_stack.clear();
        b.track_fx.clear();
    }
    // Lichtsporen kunnen pagina's toevoegen, ook in een Live Set zonder sampletrack.
    let light_tracks: Vec<_> = light_tracks(&tracks, audio_track)
        .into_iter()
        .map(|(track, devices)| {
            let paged = devices.children().find(|d| {
                if !is_on(*d) || d.tag() != "MidiEffectGroupDevice" {
                    return false;
                }
                let pages = page_branches(*d, limits.max_pages);
                // Een gewoon notenrack heeft vaak meerdere zones op dezelfde selectorwaarde.
                pages.first().is_some_and(|(first, _)| pages.iter().any(|(page, _)| page != first))
            });
            if let Some(rack) = paged {
                for (page, branch) in page_branches(rack, limits.max_pages) {
                    if branch_audible(branch) && !page_names.iter().any(|(known, _)| *known == page) {
                        page_names.push((page, name_of(branch)));
                    }
                }
            }
            (track, devices, paged)
        })
        .collect();
    let n_pages = page_names.iter().map(|p| p.0 + 1).max().unwrap_or(1);
    b.project.pages = (0..n_pages)
        .map(|i| {
            let name = page_names.iter().find(|p| p.0 == i).map(|p| p.1.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Pagina {}", i + 1));
            Page { name }
        })
        .collect();

    // ---- Lichten ----
    // Elk spoor heeft in Ableton zijn eigen ketenkiezer. De eerste met automatisering bepaalt de
    // gedeelde paginakeuze; een lichtspoor met een andere automatisering krijgt een eigen
    // paginagroep, zodat het in Automatisch zijn eigen wissels volgt.
    let schedule = |t: Node<'_>, rack: Node<'_>| chain_automation(t, rack).map(|ca| page_changes(ca.initial, &ca.points, n_pages));
    let mut shared_schedule = page_racks.iter().find_map(|(t, rack)| schedule(*t, *rack));
    let mut groups: Vec<PageGroupBuild> = Vec::new();
    let light_track_nodes: Vec<Node<'_>> = light_tracks.iter().map(|(t, _, _)| *t).collect();
    for (t, devs, paged) in light_tracks {
        if let Some(rack) = paged {
            page_racks.push((t, rack));
            let own = schedule(t, rack);
            let group = match (&own, &shared_schedule) {
                (Some(own), Some(shared)) if own != shared => Some(groups.iter().position(|g| g.schedule == *own).unwrap_or_else(|| {
                    groups.push(PageGroupBuild { names: Vec::new(), schedule: own.clone(), bindings: HashMap::new() });
                    groups.len() - 1
                })),
                (Some(own), None) => {
                    shared_schedule = Some(own.clone());
                    None
                }
                _ => None,
            };
            if let Some(g) = group {
                groups[g].names.push(name_of(t));
                std::mem::swap(&mut b.bindings, &mut groups[g].bindings);
            }
            b.enter_rack(rack);
            for (page, br) in page_branches(rack, limits.max_pages) {
                if page < n_pages
                    && branch_audible(br)
                    && let Some(inner) = branch_devices(br)
                {
                    let output = b.lights(page, inner, NoteRoute::new(range_mask(key_range(br))), true);
                    b.emit_shaped(page, &output);
                }
            }
            b.leave_rack();
            if let Some(g) = group {
                std::mem::swap(&mut b.bindings, &mut groups[g].bindings);
            }
        } else {
            for page in 0..n_pages {
                let output = b.lights(page, devs, NoteRoute::new(u128::MAX), true);
                b.emit_shaped(page, &output);
            }
        }
    }
    // Lichtsporen voor een andere Launchpad: apart omzetten als kiesbare lichtset. De meldingen
    // over devices op die sporen horen niet bij de hoofdlichten, dus de vlaggen blijven zoals ze waren.
    type LightSetBuild = (String, String, HashMap<(usize, u8), Binding>, Option<(usize, Vec<PageChange>)>);
    let mut light_set_builds: Vec<LightSetBuild> = Vec::new();
    {
        let flags = std::mem::take(&mut b.flags);
        let saved = std::mem::take(&mut b.bindings);
        for (t, port) in &elsewhere {
            let Some(devs) = track_devices(*t) else { continue };
            let paged = devs.children().find(|d| {
                if !is_on(*d) || d.tag() != "MidiEffectGroupDevice" {
                    return false;
                }
                let pages = page_branches(*d, limits.max_pages);
                pages.first().is_some_and(|(first, _)| pages.iter().any(|(page, _)| page != first))
            });
            let mut own = None;
            if let Some(rack) = paged {
                own = schedule(*t, rack).filter(|s| Some(s) != shared_schedule.as_ref());
                b.enter_rack(rack);
                for (page, br) in page_branches(rack, limits.max_pages) {
                    if page < n_pages
                        && branch_audible(br)
                        && let Some(inner) = branch_devices(br)
                    {
                        let output = b.lights(page, inner, NoteRoute::new(range_mask(key_range(br))), true);
                        b.emit_shaped(page, &output);
                    }
                }
                b.leave_rack();
            } else {
                for page in 0..n_pages {
                    let output = b.lights(page, devs, NoteRoute::new(u128::MAX), true);
                    b.emit_shaped(page, &output);
                }
            }
            light_set_builds.push((name_of(*t), port.clone(), std::mem::take(&mut b.bindings), own));
        }
        b.bindings = saved;
        b.flags = flags;
    }
    for (index, name) in random_devices {
        if b.alternate_compiled.contains(&index) {
            b.project.report.device(&format!("{name} (Alternate)"), Support::Approximated, "oplopende varianten per pad en toetszone; volgorde en fase niet gemeten in Ableton");
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, INACTIVE_NOTE);
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "de instellingen of volgende MIDI-keten worden niet nagebootst", at(index));
        }
    }
    for (index, name) in iris_devices {
        if b.iris_compiled.contains(&index) {
            b.project.report.device(&format!("{name} (direct)"), Support::Approximated, "paletstappen op gerouteerde noten; timing en loslaten afgeleid uit de patch");
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, "staat in een lichtketen die uit staat of die de vaste ketenkiezer niet kiest; doet in Ableton niets");
        } else {
            b.flags.iris = true;
            b.project.report.device_at(&name, Support::Unsupported, "Iris vereist hier nog ontbrekende MIDI-routering, of gebruikt onbekende instellingen", at(index));
        }
    }
    for (index, name) in twist_devices {
        if b.twist_compiled.contains(&index) {
            b.project.report.device(&name, Support::Approximated, "directe macro-0-wissel van de pagina; volgorde en timing niet in Ableton gemeten");
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, INACTIVE_NOTE);
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "vloeiende stand, onbekende macro of niet rechtstreeks bereikbare padtrigger", at(index));
        }
    }
    for (index, name) in multi_devices {
        if b.multi_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (Note)"),
                Support::Approximated,
                "per druk de volgende noot (toonhoogte + 0, + 1 … tot Count), zoals de patch telt; teller per pad en per pagina; resetten via Multi Reset; niet in Ableton gemeten",
            );
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "Macro-stand, onbekende instellingen of geen klank na het device", at(index));
        }
    }
    for (index, name) in multi_effect_midi_devices {
        if b.multi_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (MIDI)"),
                Support::Approximated,
                "per druk de volgende noot (toonhoogte + 0, + 1 … tot Cycle Length), zoals de patch telt; teller per pad en per pagina; resetten via Multi Reset; aanslag 127 en 150 ms niet apart nagebootst; niet in Ableton gemeten",
            );
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "MIDI-stand zonder klank of MIDI Effect Rack als laatste device erna", at(index));
        }
    }
    let reset_notes = audio_track.and_then(track_devices).map(multi_reset_notes).unwrap_or_default();
    for (index, name, on) in multi_reset_devices {
        let note = reset_notes.iter().find(|(i, _)| *i == index).map(|(_, n)| *n);
        match note {
            _ if !on => b.project.report.device(&name, Support::NotNeeded, "device staat uit"),
            Some(note) => {
                if !b.project.controls.iter().any(|c| c.event.is_none() && c.note == note && c.reset_cycles) {
                    b.project.controls.push(ProjectControl { note, reset_cycles: true, ..Default::default() });
                }
                let place = note_to_pad(note).map_or_else(|| format!("noot {note}"), |_| format!("knop {note}"));
                b.project.report.device(&name, Support::Approximated, &format!("{place} zet de Multi-tellers terug naar de eerste variant; PadPlay zet daarbij ook andere wisselende varianten terug"));
            }
            None => b.project.report.device_at(&name, Support::Unsupported, "staat niet in een keten met één vaste toets", at(index)),
        }
    }
    for (index, name) in multi_light_devices {
        if b.multi_light_compiled.contains(&index) {
            b.project.report.device(&name, Support::Approximated, "vaste volgorde van de opgeslagen slots bij indrukken, inclusief lege slots; fase en lichtreset niet in Ableton gemeten");
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, INACTIVE_NOTE);
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "geen ondersteunde cyclus met één inkomende noot en leesbare lichtbestanden", at(index));
        }
    }
    if b.all_notes_pads > 0 {
        let n = b.all_notes_pads;
        b.project.report.issue(Severity::Info, format!("{n} Drum-Rack-pad(s) staan op \"All Notes\" met een Drum Rack erin: elke noot gaat ongewijzigd door naar die binnenste Drum Rack, waarvan de pads de echte pads zijn; niet in Ableton nagemeten"));
    }
    if b.nested_drums > 0 {
        let n = b.nested_drums;
        b.project.report.issue(
            Severity::Info,
            format!("{n} klank(en) komen uit een Drum Rack binnen een pad: de pad geeft zijn noot door, zoals in Ableton; afknijpgroepen van de binnenste Drum Rack worden niet nagebootst"),
        );
    }
    for (index, name, tag) in shape_devices {
        if b.shape_compiled.contains(&index) {
            let note = match tag {
                "MidiVelocity" => "aanslag (lichtkleur) in een lichtketen, ook via rackmacro's; uitgaande noten worden licht. Invoer 127 aangenomen (Mini MK3); niet gemeten in Ableton",
                "MidiArpeggiator" => "Up, Down of Diverge met vrije snelheid en Gate; Diverge volgt het Live 11-diagram, vaste macro's volgen opgeslagen waarden; niet gemeten in Ableton",
                _ => "lengte en start bij indrukken of loslaten in een lichtketen, ook via rackmacro's; gesynchroniseerde lengtes afgeleid (alleen 1/16 bevestigd), niet gemeten in Ableton",
            };
            match velocity_extras.iter().find(|e| e.0 == index) {
                Some(&(_, random, curved)) if random || curved => {
                    let mut extra = String::from(note);
                    if random {
                        extra.push_str("; Random is in Ableton willekeurig: hier zonder afwijking (het midden van de spreiding), dus elke druk dezelfde kleur");
                    }
                    if curved {
                        extra.push_str("; Drive/Compand: alleen aanslagen op de uiteinden van de kromme (die blijven vast), de vorm ertussen is niet bekend");
                    }
                    b.project.report.device(&format!("{name} (licht, benaderd)"), Support::Approximated, &extra);
                }
                _ => b.project.report.device(&format!("{name} (licht)"), Support::Approximated, note),
            }
        } else if b.audio_lengths_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (paginawissel)"),
                Support::Approximated,
                "verschuift een paginawissel (Twist) erna: start bij indrukken of bij het einde van de vorige noot, lengte × Gate; niet gemeten in Ableton",
            );
        } else if b.velocity_before_iris.contains(&index) {
            b.project.report.device(
                &format!("{name} (voor Iris)"),
                Support::NotNeeded,
                "dynamische aanslag vlak voor een Iris: de Iris gebruikt van de aanslag alleen aan/uit en de vaste stand (geen Gate) laat geen noot weg, dus het licht verandert niet (statisch uit de patch afgeleid)",
            );
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, "staat in een lichtketen die uit staat of die de vaste ketenkiezer niet kiest; doet in Ableton niets");
        } else if full_velocity.contains(&index) {
            b.project.report.device(
                &format!("{name} (127)"),
                Support::NotNeeded,
                "zet elke aanslag op 127; de Launchpad Mini MK3 stuurt al altijd 127, dus dit verandert niets (bij een aanslaggevoelige Launchpad niet nagebootst)",
            );
        } else {
            let note = match tag {
                "MidiVelocity" => "past de aanslag (de lichtkleur) aan; hier niet nagebootst (dynamische instelling of onbekende plek in de keten)",
                "MidiArpeggiator" => "speelt noten na elkaar; deze stijl, gesynchroniseerde snelheid of plek in de keten wordt niet nagebootst",
                _ => "verandert de nootlengte; hier niet nagebootst (dynamische instelling of onbekende plek in de keten)",
            };
            b.project.report.device_at(&name, Support::Unsupported, note, at(index));
        }
    }
    for (index, name, neutral) in note_devices {
        if neutral {
            b.project.report.device(&name, Support::NotNeeded, "toonhoogte 0 over het hele notenbereik");
        } else if b.note_transforms_compiled.contains(&index) {
            b.project.report.device(&format!("{name} (statisch)"), Support::Approximated, "vaste notenmapping in een lichtketen; geen dynamische parameters of referentiemeting");
        } else if b.audio_pitch_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (vóór klanken)"),
                Support::Approximated,
                "vaste verschuiving: de noot kiest daarna een andere pad of toetszone in het rack erna; de toonhoogte van een Simpler zelf verandert in PadPlay niet mee",
            );
        } else if b.inactive_devices.contains(&index) {
            b.project.report.device(&name, Support::NotNeeded, INACTIVE_NOTE);
        } else {
            let label = if name == "MidiPitcher" { format!("{name} (transponeert)") } else { name };
            b.project.report.device_at(&label, Support::Unsupported, "de instellingen of positie in de MIDI-keten worden niet nagebootst", at(index));
        }
    }

    // ---- Paginaknoppen ----
    if let Some(pages) = b.flags.page_switcher_pages {
        for i in 0..pages.min(n_pages).min(8) {
            b.project.page_buttons.push(PageButton { note: 100 + i as u8, page: i });
        }
    }
    if b.project.page_buttons.is_empty() {
        let mut routes = page_racks.iter().filter_map(|(_, rack)| legacy_page_buttons(*rack, n_pages));
        if let Some(buttons) = routes.next()
            && routes.all(|other| other == buttons)
        {
            b.project.page_buttons = buttons;
        }
    }

    // ---- Tijdlijnen ----
    let tutorial_track = tracks.iter().copied().find(|t| is_tutorial(*t) && Some(*t) != audio_track);
    let (perf, perf_first) = audio_track.map(arrangement_notes).unwrap_or_default();
    let (tut, tut_first) = tutorial_track.map(arrangement_notes).unwrap_or_default();
    // Groepen en sends van audiosporen met clips op de tijdlijn.
    for &t in tracks.iter().filter(|t| t.tag() == "AudioTrack" && t.path("DeviceChain/MainSequencer/Sample/ArrangerAutomation/Events").is_some_and(|e| e.children().any(|c| c.tag() == "AudioClip"))) {
        let fx = b.outer_fx(t, &tracks, false);
        if !fx.is_empty() {
            b.timeline_fx.insert(t.document_index(), fx);
        }
    }
    // Tempokaart in tellen van het arrangement (nog niet verschoven) voor de warpclips.
    let arrangement_tempo = tempo_envelope.as_ref().map_or_else(|| TempoMap::constant(b.project.bpm), |e| TempoMap::new(&tempo_points(e, 0.0), b.project.bpm));
    let (mut audio, arranged) = b.arrangement_audio(&tracks, &arrangement_tempo);
    arranged.report(&mut b.project.report);
    let (arranged_skipped, arranged_approximate, arranged_envelopes) = (arranged.skipped, arranged.rendered + arranged.envelopes, arranged.envelopes);
    // Delay en Saturator buiten returns.
    for (index, name) in delay_devices {
        match b.fx_place.get(&index) {
            Some((_, place)) => b.project.report.device(
                &format!("{name} ({place})"),
                Support::Approximated,
                "echo's vooraf in de klank, met staart: tijd (sync op het projecttempo of in ms, met offset), terugkoppeling, Dry/Wet, ping-pong en filter; geen modulatie en geen tempowissels; bij pads breekt loslaten of afknijpen de staart af; niet gemeten in Ableton",
            ),
            None => b.project.report.device_at(&name, Support::Unsupported, "Delay met Freeze of automatisering, of op een spoor of in een keten zonder nagebootste klank", at(index)),
        }
    }
    for (index, name) in saturator_devices {
        match b.fx_place.get(&index) {
            Some((_, place)) => b.project.report.device(
                &format!("{name} ({place})"),
                Support::Approximated,
                "Drive, Output en Dry/Wet met één zachte kromme (of harde grens bij Digital Clip), per klank vooraf; Color, oversampling en het verschil tussen de krommen niet; niet lineair, dus bij overlappende klanken anders dan op de som; niet gemeten in Ableton",
            ),
            None => b.project.report.device_at(
                &name,
                Support::Unsupported,
                "Saturator met Sinoid Fold of Waveshaper, met automatisering, op een groep of return, of in een keten zonder nagebootste klank",
                at(index),
            ),
        }
    }
    // Audio-effecten op returns met hoorbare sends.
    for (index, name, ri) in return_devices {
        if b.fx_place.get(&index).is_some_and(|(_, place)| *place == "return") {
            b.project.report.device(
                &format!("{name} (return met send)"),
                Support::Approximated,
                "returnspoor met hoorbare sends: als parallelle stroom vooraf in elke klank die ernaar stuurt (send-niveau, vóór of na de fader, volume en panorama van de return), met staart; niet-lineaire stappen op het spoor of de groep na de send werken in PadPlay ook op de return-tak; niet gemeten in Ableton",
            );
        } else if b.sends_compiled.iter().any(|(_, r)| *r == ri) {
            b.project.report.device_at(
                &name,
                Support::Unsupported,
                "staat op een returnspoor met hoorbare sends, maar dit effect zelf wordt in de return-keten niet nagebootst (niet lineair, automatisering, Freeze of binnen een rack); de rest van de return klinkt wel",
                at(index),
            );
        } else {
            b.project.report.device_at(
                &name,
                Support::Unsupported,
                "staat op een returnspoor met hoorbare sends vanaf sporen waarvan PadPlay de klank niet nabootst (of vanaf een andere return, of met de fader op −∞)",
                at(index),
            );
        }
    }
    // Filters en galm pas nu melden: ook de audioclips op de tijdlijn kunnen ze gebruiken.
    // Tempo Changer: in het arrangement via de mastertempo-lijn; bij vrij spelen alleen als hij in
    // de keten van een pad staat (dan zet die druk het tempo). De patch wordt niet uitgevoerd.
    for (index, name, on) in tempo_changers {
        let free = b.tempo_changers_compiled.contains(&index);
        let (support, note) = match (on, tempo_envelope.is_some(), free) {
            (false, _, _) => (Support::NotNeeded, "device staat uit"),
            (true, true, true) => (
                Support::Approximated,
                "in Automatisch en Leren volgt het tempo de mastertempo-automatisering van het arrangement; bij vrij spelen zet een druk op deze pad het opgeslagen tempo (met overgang en vertraging van de 2020-versie, in stappen van 50 ms); lichtclips in tellen die daarna starten volgen het nieuwe tempo, lopende clips en klanken niet",
            ),
            (true, true, false) => (
                Support::Approximated,
                "in Automatisch en Leren volgt het tempo de mastertempo-automatisering van het arrangement; bij vrij spelen verandert een druk het tempo niet: het device staat niet in de keten van een pad (bijv. op een eigen MIDI-spoor met een ketenkiezer)",
            ),
            (true, false, true) => (
                Support::Approximated,
                "geen tempo-automatisering in het arrangement; bij vrij spelen zet een druk op deze pad het opgeslagen tempo (met overgang en vertraging van de 2020-versie, in stappen van 50 ms)",
            ),
            (true, false, false) => (Support::Unsupported, "geen tempo-automatisering in het arrangement en niet in de keten van een pad; een druk verandert het tempo niet"),
        };
        if free {
            b.project.report.device(&format!("{name} (vrij spelen)"), support, note);
        } else {
            b.project.report.device(&name, support, note);
        }
    }
    for (index, name) in filter_devices {
        if b.filter_compiled.contains(&index) {
            b.project.report.device(&format!("{name} (vast)"), Support::Approximated, "vaste laag- of hoogdoorlaat vooraf in de klank (12/24 dB, Clean); resonantie benaderd; niet gemeten in Ableton");
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "Auto Filter met LFO, envelop, drive, ander circuit of filtertype, automatisering, of buiten de keten van een pad", at(index));
        }
    }
    for (index, name) in compressor_devices {
        if bus_compressors.contains(&index) {
            b.project.report.device(
                &format!("{name} (na het optellen)"),
                Support::Approximated,
                "Peak-compressor op de som van het spoor: drempel, ratio, zachte knie, attack, release, Dry/Wet en makeup; automatische makeup aangenomen (0 dBFS blijft 0 dBFS); een sidechain zonder bron telt als uit; niet gemeten in Ableton",
            );
        } else {
            b.project.report.device_at(
                &name,
                Support::Unsupported,
                "Compressor buiten de som van het audiospoor, in RMS- of Expand-stand, met automatisering of met een sidechain van een ander spoor",
                at(index),
            );
        }
    }
    for (index, name, on_track) in reverb_devices {
        if b.fx_place.get(&index).is_some_and(|(_, place)| *place == "op de groep") {
            b.project.report.device(
                &format!("{name} (op de groep)"),
                Support::Approximated,
                "galm op een groepsspoor vooraf berekend in elke klank van de sporen in die groep, met staart; alleen op de droge tak (een send gaat in Ableton buiten de groep om); geen vroege reflecties of chorus; niet gemeten in Ableton",
            );
        } else if on_track && b.reverb_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (op het spoor)"),
                Support::Approximated,
                "galm op spoorniveau vooraf berekend in elke klank van dat spoor (pads of audioclips op de tijdlijn), met staart; galmtijd, voorvertraging, grootte, Dry/Wet, invoerfilter en high shelf; geen vroege reflecties of chorus; niet-lineaire effecten ervoor (Compressor, Phaser) tellen niet mee; niet gemeten in Ableton",
            );
        } else if on_track {
            b.project.report.device_at(&name, Support::Unsupported, "galm op een spoor zonder nagebootste klanken, met Freeze of met automatisering", at(index));
        } else if b.reverb_compiled.contains(&index) {
            b.project.report.device(
                &format!("{name} (in de klank)"),
                Support::Approximated,
                "galm vooraf berekend in de klank van de pad, met staart: galmtijd, voorvertraging, grootte, Dry/Wet, invoerfilter en high shelf; geen vroege reflecties of chorus, en loslaten of afknijpen breekt de staart af; niet gemeten in Ableton",
            );
        } else {
            b.project.report.device_at(&name, Support::Unsupported, "galm staat in een rackketen die geen klank van een pad is; vereist een eigen audiobus voor die keten", at(index));
        }
    }
    let origin = [perf_first, tut_first, audio.first().map(|a| a.beat)].into_iter().flatten().fold(f64::INFINITY, f64::min);
    let origin = if origin.is_finite() { origin } else { 0.0 };
    for a in &mut audio {
        a.beat -= origin;
    }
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
    let mut handled: Vec<String> = b.selected_automations.keys().chain(&b.cycled_automations).chain(&b.volume_followed).cloned().collect();
    let mut auto_pages: Option<(usize, Vec<PageChange>)> = None;
    // Dezelfde wissels, maar elk punt waar de waarde verandert apart (ook als het op dezelfde
    // pagina uitkomt): de grenzen voor het nakijken van de stukken.
    let mut auto_raw: Option<(usize, Vec<PageChange>)> = None;
    let automations: Vec<ChainAutomation> =
        page_racks.iter().filter_map(|(t, rack)| chain_automation(*t, *rack)).chain(page_macros.iter().filter_map(|(t, p)| param_automation(*t, *p)).filter(|a| !a.points.is_empty())).collect();
    for ca in automations {
        {
            // Blok behouden: zelfde opbouw als de lus over de ketenkiezers.
            handled.push(ca.id);
            let (start, mut changes) = page_changes(ca.initial, &ca.points, n_pages);
            for c in &mut changes {
                c.beat = (c.beat - origin).max(0.0);
            }
            if auto_pages.is_none() {
                auto_pages = Some((start, changes));
                let to_page = |v: f64| (v.round().max(0.0) as usize).min(n_pages.saturating_sub(1));
                let mut prev = ca.initial;
                let mut raw = Vec::new();
                for &(beat, v) in &ca.points {
                    if prev.is_some_and(|p| p == v) {
                        continue;
                    }
                    prev = Some(v);
                    raw.push(PageChange { beat: (beat - origin).max(0.0), page: to_page(v) });
                }
                auto_raw = Some((start, raw));
            }
        }
    }
    let group_changes: usize = groups.iter().map(|g| g.schedule.1.len()).sum();
    for g in groups {
        let mut bindings: Vec<Binding> = g.bindings.into_values().filter(|v| v.page < n_pages).collect();
        if bindings.is_empty() {
            continue;
        }
        bindings.sort_by_key(|x| (x.page, x.note));
        let (start_page, mut page_changes) = g.schedule;
        for c in &mut page_changes {
            c.beat = (c.beat - origin).max(0.0);
        }
        b.project.page_groups.push(PageGroup { name: g.names.join(", "), bindings, start_page, page_changes });
    }
    for (name, port, bindings, own) in light_set_builds {
        let mut bindings: Vec<Binding> = bindings
            .into_values()
            .filter(|v| v.page < n_pages)
            .filter_map(|mut v| {
                // Alleen licht: een paginawissel uit zo'n spoor hoort bij die andere Launchpad.
                fn lights_only(actions: &mut Vec<Action>) {
                    actions.retain_mut(|a| match a {
                        Action::StartLight { .. } | Action::StopLight { .. } => true,
                        Action::Cycle { variants } | Action::Select { variants, .. } => {
                            variants.iter_mut().for_each(lights_only);
                            variants.iter().any(|v| !v.is_empty())
                        }
                        _ => false,
                    });
                }
                lights_only(&mut v.press);
                lights_only(&mut v.release);
                (!v.press.is_empty() || !v.release.is_empty()).then_some(v)
            })
            .collect();
        bindings.sort_by_key(|x| (x.page, x.note));
        let (devices, input) = elsewhere_devices.iter().find(|(n, _, _)| *n == name).map_or((0, None), |(_, c, i)| (*c, i.clone()));
        let input = input.map(|i| format!("; in Ableton reageert het op de knoppen van {i}, hier op dezelfde knoppen van jouw Launchpad")).unwrap_or_default();
        let target = if port.to_ascii_lowercase().contains("launchpad") { "een andere Launchpad" } else { "een ander MIDI-apparaat" };
        if bindings.is_empty() {
            b.project.report.device(
                &format!("Lichtspoor {name}"),
                Support::Unsupported,
                &format!("stuurt zijn lichten naar {target} ({port}); de {devices} devices op dit spoor gaven geen lichten die PadPlay kan omzetten"),
            );
            continue;
        }
        let own_pages = own.map(|(start, mut changes)| {
            for c in &mut changes {
                c.beat = (c.beat - origin).max(0.0);
            }
            (start.min(n_pages - 1), changes)
        });
        b.project.report.device(
            &format!("Lichtspoor {name}"),
            Support::Approximated,
            &format!(
                "stuurt zijn lichten naar {target} ({port}); omgezet als aparte lichtset ({} knoppen) die je in de speler kunt kiezen in plaats van de hoofdlichten; standaard niet gespeeld{input}",
                bindings.len()
            ),
        );
        b.project.light_sets.push(LightSet { name, port, bindings, own_pages });
    }
    if !b.project.page_groups.is_empty() {
        let names: Vec<&str> = b.project.page_groups.iter().map(|g| g.name.as_str()).collect();
        // Een waarschuwing zolang niet in Ableton is nagemeten hoe een overschreven automatisering
        // zich na het openen gedraagt (de Live Set bewaart daar geen vlag voor).
        b.project.report.issue(
            Severity::Warning,
            format!(
                "Eigen pagina-automatisering op {}: in Automatisch volgen die lichten hun eigen paginawissels, zoals de automatisering in de Live Set; niet in Ableton nagemeten. Paginaknoppen wisselen alle sporen samen",
                names.join("; ")
            ),
        );
    }
    // Zonder automatisering en zonder paginaknoppen in de opname zelf: de paginaknoppen uit de
    // tutorial van dezelfde Set (Vize: de opname bevat alleen padnoten, de tutorial drukt 100–107
    // op dezelfde tellen van het arrangement).
    let perf_has_page_notes = perf.iter().any(|n| b.project.page_buttons.iter().any(|p| p.note == n.note));
    let tutorial_pages = (auto_pages.is_none() && !perf.is_empty() && !perf_has_page_notes).then(|| tutorial_page_changes(&tut, &b.project.page_buttons, origin)).filter(|(_, c)| !c.is_empty());
    if tutorial_pages.is_some() {
        b.project.report.issue(Severity::Info, "Paginawissels van Automatisch overgenomen uit de tutorial: de opname zelf bevat geen paginaknoppen");
    }
    let tempo_points = tempo_envelope.as_ref().map(|e| tempo_points(e, origin)).unwrap_or_default();
    let has_tempo_map = !tempo_points.is_empty();
    if !tempo_points.is_empty() {
        let map = TempoMap::new(&tempo_points, b.project.bpm);
        let (start, saved) = (b.project.bpm, saved_bpm);
        let (lo, hi) = map.points().iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.bpm), hi.max(p.bpm)));
        b.project.report.issue(
            Severity::Info,
            format!(
                "Tempowissels in het arrangement ({} punten, {lo:.0}–{hi:.0} BPM) worden in Automatisch en Leren gevolgd; vrij spelen en lichtclips gebruiken het begintempo {start:.0} BPM{}",
                map.points().len(),
                if (saved - start).abs() > 0.01 { format!(" (de Set was opgeslagen op {saved:.2} BPM)") } else { String::new() }
            ),
        );
    }
    if !perf.is_empty() || !audio.is_empty() {
        let (start_page, page_changes) = auto_pages.clone().or(tutorial_pages).unwrap_or((0, Vec::new()));
        b.project.timelines.push(Timeline {
            name: "Uitvoering (arrangement)".into(),
            kind: TimelineKind::Performance,
            origin: Origin::Original,
            start_page,
            notes: shift(perf),
            audio,
            guide_color: None,
            page_changes,
            tempo: tempo_points.clone(),
        });
    }
    if !tut.is_empty() {
        b.project.timelines.push(Timeline {
            name: "Tutorial".into(),
            kind: TimelineKind::Tutorial,
            origin: Origin::Original,
            start_page: 0,
            notes: shift(tut),
            audio: Vec::new(),
            guide_color: b.flags.guide_velocity,
            page_changes: Vec::new(),
            tempo: tempo_points,
        });
    }
    // Overige automatisering (niet constant) wordt niet afgespeeld, tenzij ze niets doet wat
    // PadPlay nodig heeft of al via een andere lijn gevolgd wordt.
    // Per niet gevolgde lijn: welke parameter, van welk device, waar (voor het rapport).
    let mut automation: Vec<String> = Vec::new();
    let mut automation_not_needed = 0usize;
    let mut automation_via_tempo = 0usize;
    for t in &tracks {
        let Some(envs) = t.path("AutomationEnvelopes/Envelopes") else { continue };
        for e in envs.children() {
            let id = e.val("EnvelopeTarget/PointeeId");
            if id.is_some_and(|id| handled.iter().any(|h| h == id)) {
                continue;
            }
            let values: Vec<&str> = e.path("Automation/Events").map(|ev| ev.children().filter_map(|x| x.attr("Value")).collect()).unwrap_or_default();
            if values.windows(2).any(|w| w[0] != w[1]) {
                match id.map(|id| automation_kind(doc.root(), id, has_tempo_map)) {
                    Some(AutomationKind::NotNeeded) => automation_not_needed += 1,
                    Some(AutomationKind::ViaTempo) => automation_via_tempo += 1,
                    _ => automation.push(id.map_or_else(|| "onbekende parameter".to_string(), |id| automation_label(doc.root(), id))),
                }
            }
        }
    }
    let followed = auto_pages.as_ref().map(|a| a.1.len()).unwrap_or(0) + group_changes;

    // ---- Afronden ----
    let mut bindings: Vec<Binding> = b.bindings.drain().map(|(_, v)| v).filter(|v| v.page < n_pages).collect();
    bindings.sort_by_key(|x| (x.page, x.note));
    if bindings.len() + b.project.page_groups.iter().map(|g| g.bindings.len()).sum::<usize>() > limits.max_bindings {
        anyhow::bail!(tf!("het project heeft meer dan {} pads met acties", "the project has more than {} pads with actions", limits.max_bindings));
    }
    b.project.bindings = bindings;
    // Lege pads die toch iets doen (bijv. alleen licht) zijn niet leeg.
    let mut empty = std::mem::take(&mut b.project.empty_pads);
    empty.retain(|e| e.page < n_pages && !b.project.has_binding(e.page, e.note));
    empty.sort_by_key(|e| (e.page, e.note));
    empty.dedup();
    b.project.empty_pads = empty;
    // Opname zonder paginawissels terwijl drukken op een andere pagina horen (Disciple): de
    // paginaknoppen gingen buiten de opname om. Afleiden, en dat duidelijk melden.
    if b.project.page_groups.is_empty()
        && let Some(i) = b.project.timelines.iter().position(|t| t.kind == TimelineKind::Performance && t.page_changes.is_empty())
        && let Some((start, changes)) = b.project.infer_page_changes(&b.project.timelines[i].notes, b.project.timelines[i].start_page)
    {
        let n = changes.len();
        let t = &mut b.project.timelines[i];
        t.start_page = start;
        t.page_changes = changes;
        b.project.report.issue(
            Severity::Warning,
            format!(
                "Paginawissels in Automatisch afgeleid ({n}): de Live Set bewaart ze niet, want de paginaknoppen gaan buiten de opname om. PadPlay kiest per druk een pagina waar die pad bestaat, met zo min mogelijk wissels; niet in Ableton nagemeten"
            ),
        );
    } else if let Some(i) = b.project.timelines.iter().position(|t| t.kind == TimelineKind::Performance && !t.page_changes.is_empty())
        && let Some((start, changes, fixed)) = {
            let t = &b.project.timelines[i];
            let (start, raw) = auto_raw.as_ref().map(|(s, r)| (*s, r.as_slice())).unwrap_or((t.start_page, t.page_changes.as_slice()));
            b.project.correct_page_segments(&t.notes, start, raw)
        }
    {
        let t = &mut b.project.timelines[i];
        t.start_page = start;
        t.page_changes = changes;
        b.project.report.issue(
            Severity::Warning,
            format!(
                "Paginawissels in Automatisch: {fixed} stuk(ken) volgen een andere pagina dan de automatisering, omdat de drukken daar op de pagina van de automatisering niet bestaan. Wisseltijden ongewijzigd; niet in Ableton nagemeten"
            ),
        );
    }
    let mut assets: Vec<Asset> = b.assets.iter().map(|(s, d)| Asset { source: s.clone(), dest: d.clone() }).collect();
    assets.sort_by(|a, c| a.dest.cmp(&c.dest));
    let title = als_name.trim_end_matches(".als").trim().to_string();
    let source = match &manager {
        Some(m) => format!("{creator} · {m}"),
        None => creator.clone(),
    };
    b.project.meta = Meta { title, source, source_format: SourceFormat::AbletonLive, ..Default::default() };
    if apollo_connectors.is_empty() && b.project.lights.is_empty() && apollo_file(resolver, als_name).is_some() {
        // Geen enkel licht in de Set, wel een Apollo-project ernaast: de Launchpad gaat dan
        // rechtstreeks naar Apollo Studio (zonder route in de Set). Die lichten overnemen.
        apollo_connectors.push(("Apollo-project naast de Set".to_string(), "; de Set stuurt niets naar Apollo, aangenomen is dat Apollo de Launchpad zelf leest".to_string()));
    }
    if !apollo_connectors.is_empty() {
        merge_apollo(&mut b, resolver, &apollo_connectors, als_name);
    }
    b.project.report.missing_files = b.missing.clone();
    b.flags.automation_not_needed = automation_not_needed;
    b.flags.automation_via_tempo = automation_via_tempo;
    // Sporen die PadPlay gebruikt: klanken, lichten (ook lichtsets en Apollo-routes) en tutorial.
    let mut followed_tracks = light_track_nodes;
    followed_tracks.extend(audio_track);
    followed_tracks.extend(tutorial_track);
    followed_tracks.extend(elsewhere.iter().map(|(t, _)| *t));
    followed_tracks.extend(apollo_routes.iter().map(|(t, _)| *t));
    let unfollowed = unfollowed_tracks(&tracks, &followed_tracks);
    if !unfollowed.is_empty() {
        b.project.report.issue(
            Severity::Warning,
            format!("{} MIDI-spoor/sporen met clips, instrumenten of lichtdevices doen in PadPlay niet mee (geen klank- of lichtroute vanaf de pads): {}", unfollowed.len(), unfollowed.join("; ")),
        );
    }
    report(&mut b, audio_track.is_some(), (arranged_skipped, arranged_approximate, arranged_envelopes), &automation, followed);
    // Lichtclips die alleen nog als laagkopie gebruikt worden, hoeven niet mee.
    b.project.drop_unused_lights();
    Ok(Converted { project: b.project, assets })
}

/// Aantal pads (pagina, noot) met een actie die aan `want` voldoet, over alle paginagroepen.
fn distinct_pads(p: &Project, want: impl Fn(&Action) -> bool) -> usize {
    p.all_bindings().filter(|x| x.press_actions().any(&want)).map(|x| (x.page, x.note)).collect::<HashSet<_>>().len()
}

/// Apollo-projecten in de projectmap, zonder Apollo's automatische back-ups.
fn apollo_candidates(resolver: &Resolver) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = resolver.by_name.iter().filter(|(k, _)| k.ends_with(".approj")).flat_map(|(_, v)| v.iter().cloned()).collect();
    all.sort();
    let backup = |p: &PathBuf| {
        p.file_name().is_some_and(|f| f.to_string_lossy().to_lowercase().contains("autosave"))
            || p.parent().and_then(|d| d.file_name()).is_some_and(|d| d.to_string_lossy().to_lowercase().ends_with("backups"))
    };
    let kept: Vec<PathBuf> = all.iter().filter(|p| !backup(p)).cloned().collect();
    if kept.is_empty() { all } else { kept }
}

/// Het Apollo-project bij deze Set: het enige, of dat met de naam van de Set (precies, of erin,
/// zoals "Lights - Shadow" bij "Shadow").
fn apollo_file(resolver: &Resolver, als_name: &str) -> Option<PathBuf> {
    let candidates = apollo_candidates(resolver);
    let stem = als_name.trim_end_matches(".als").trim().to_lowercase();
    let name = |p: &PathBuf| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    match candidates.as_slice() {
        [one] => Some(one.clone()),
        many => many.iter().find(|p| name(p) == stem).or_else(|| (!stem.is_empty()).then(|| many.iter().find(|p| name(p).contains(&stem))).flatten()).cloned(),
    }
}

/// Apollo Connector: de Set stuurt de padnoten naar Apollo Studio, dat de lichten maakt. Het
/// Apollo-project ernaast (in de projectmap) wordt statisch omgezet en samengevoegd.
fn merge_apollo(b: &mut Builder<'_>, resolver: &Resolver, connectors: &[(String, String)], als_name: &str) {
    let report = |b: &mut Builder<'_>, support: Support, note: &str| {
        for (name, extra) in connectors {
            b.project.report.device(name, support, &format!("{note}{extra}"));
        }
    };
    let candidates = apollo_candidates(resolver);
    let file = apollo_file(resolver, als_name);
    let Some(file) = file else {
        let why =
            if candidates.is_empty() { "geen .approj-bestand in de projectmap; de lichten staan in Apollo Studio" } else { "meerdere .approj-bestanden en geen met (een deel van) de naam van de Set" };
        report(b, Support::Unsupported, why);
        return;
    };
    // Via de resolver: dan telt het Apollo-bestand mee in de vingerafdruk van de importcache.
    let rel = rel_path(resolver.base(), &file);
    resolver.resolve(rel.as_deref(), None);
    let file_name = file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = match std::fs::metadata(&file) {
        Ok(m) if m.len() <= b.limits.max_xml_bytes => std::fs::read(&file).ok(),
        _ => None,
    };
    let converted = bytes.as_deref().map(|bytes| super::apollo_play::convert(bytes, &file_name));
    let Some(Ok(converted)) = converted else {
        report(b, Support::Unsupported, &format!("{file_name} kon niet gelezen worden (te groot of onbekend formaat)"));
        return;
    };
    let m = super::apollo_play::merge_into(&mut b.project, converted.project);
    b.apollo_merged = Some((file_name.clone(), m.buttons));
    let mut note = format!("lichten uit {file_name} (Apollo Studio, statisch doorgerekend): {} knoppen", m.buttons);
    if m.pages > 1 {
        note.push_str(&format!(" op {} pagina's; Apollo-pagina's volgen de pagina's van de Set", m.pages));
    }
    if m.dropped_pages > 0 {
        note.push_str(&format!("; {} knoppen op Apollo-pagina's die de Set niet heeft", m.dropped_pages));
    }
    note.push_str("; niet tegen Apollo gemeten");
    report(b, Support::Approximated, &note);
}

/// `arranged`: arrangement-audioclips (overgeslagen, benaderd, met clipautomatisering).
fn report(b: &mut Builder<'_>, has_audio_track: bool, arranged: (usize, usize, usize), automation_lines: &[String], followed_pages: usize) {
    let automation = automation_lines.len();
    let (arranged_skipped, arranged_approximate, arranged_envelopes) = arranged;
    let mut report = std::mem::take(&mut b.project.report);
    let p = &b.project;
    let sound_pads = p.bindings.iter().filter(|x| x.press_actions().any(|a| matches!(a, Action::PlaySample { .. }))).count();
    let missing = report.missing_files.len();
    let r = &mut report;
    // Audio
    let arranged = p.timeline(TimelineKind::Performance).map_or(0, |t| t.audio.len());
    if arranged > 0 {
        let partial = arranged_skipped > 0 || arranged_approximate > 0 || missing > 0;
        r.area(AREA_AUDIO, if partial { Level::Partial } else { Level::Full }, format!("{sound_pads} pads met geluid en {arranged} afspeelbare audioclips op de tijdlijn"));
    } else if p.samples.is_empty() && arranged_skipped > 0 {
        r.area(AREA_AUDIO, Level::None, "Geen afspeelbare audioclips op de Ableton-tijdlijn");
    } else if !has_audio_track || (p.samples.is_empty() && missing == 0) {
        r.area(AREA_AUDIO, Level::Absent, "Geen Drum Rack met samples gevonden");
    } else if p.samples.is_empty() {
        r.area(AREA_AUDIO, Level::None, format!("Alle {missing} samples ontbreken"));
    } else if missing > 0 {
        r.area(AREA_AUDIO, Level::Partial, format!("{} klanken, {missing} bestanden ontbreken", p.samples.len()));
    } else if arranged_skipped > 0 {
        r.area(AREA_AUDIO, Level::Partial, format!("{} klanken op pads. De audioclips op de tijdlijn worden niet afgespeeld", p.samples.len()));
    } else {
        r.area(AREA_AUDIO, Level::Full, format!("{} klanken", p.samples.len()));
    }
    if arranged_skipped > 0 {
        r.issue(Severity::Warning, format!("{arranged_skipped} arrangement-audioclips overgeslagen wegens ontbrekende bestanden, ongeldige instellingen of warpmarkers"));
    }
    if arranged_envelopes > 0 {
        r.issue(Severity::Warning, format!("{arranged_envelopes} arrangement-audioclips spelen zonder hun clipautomatisering (clip-envelopes)"));
    }
    // Pads
    if sound_pads == 0 {
        let light_pads = distinct_pads(p, |a| matches!(a, Action::StartLight { .. }));
        if light_pads > 0 {
            r.area(AREA_PADS, Level::Full, format!("{light_pads} pads met licht"));
        } else {
            r.area(AREA_PADS, if has_audio_track { Level::None } else { Level::Absent }, "Geen afspeelbare pads gevonden");
        }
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
    let originals = p.lights.len()
        - b.resonator_clips.values().map(Vec::len).sum::<usize>()
        - b.iris_clips.len()
        - b.layered.len()
        - b.shaped_clips.len()
        - b.recolored.len()
        - b.delayed_clips.len()
        - b.racked.values().filter(|v| v.is_some()).count();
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
        if !b.iris_clips.is_empty() {
            notes.push(format!("Iris-kleurreeksen benaderd in {} lichtclips", b.iris_clips.len()));
        }
        if b.iris_after_rack > 0 {
            notes.push(format!("{} Iris na een rack kleurt de Resonator-golf erin (afgeleid uit de routering)", b.iris_after_rack));
        }
        if b.flags.iris && !b.iris_gaps.is_empty() {
            notes.push(format!("Iris na een route die PadPlay niet volgt, niet nagebootst ({})", b.iris_gaps.join("; ")));
        } else if b.flags.iris {
            notes.push("Iris-routes of instellingen ontbreken".into());
        }
        if b.shaped_pads > 0 {
            notes.push(format!("noten uit Velocity/Note Length als licht op {} pads ({} clips, timing afgeleid)", b.shaped_pads, b.shaped_clips.len()));
        }
        let racked = b.racked.values().filter(|v| v.is_some()).count();
        if racked > 0 {
            notes.push(format!("{racked} lichtclips uit lichtbestanden door een notenrack (Velocity, Note Length, toonhoogte) op {} pads, timing afgeleid", b.racked_pads));
        }
        if !b.recolored.is_empty() {
            notes.push(format!("{} lichtclips omgekleurd door een Velocity erachter", b.recolored.len()));
        }
        if b.flags.shaped_timing {
            notes.push("een lichtbestand dat Note Length pas later start, begint hier bij de druk".into());
        }
        if b.flags.depths {
            notes.push("niet alle Depths-lichtlagen gelezen; daar wint de laatste kleur".into());
        }
        if !b.layered.is_empty() {
            let layers: std::collections::BTreeSet<Depth> = b.layered.keys().map(|(_, d)| *d).collect();
            let n = layers.len();
            notes.push(format!("Depths-lichtlagen nagebootst ({n} {}, afgeleid uit de patch)", if n == 1 { "laag" } else { "lagen" }));
        }
        let sets = b.project.light_sets.len();
        if sets > 0 {
            notes.push(format!("{sets} lichtspo(o)r(en) voor andere Launchpads als aparte lichtset te kiezen in de speler (standaard de hoofdlichten)"));
        }
        if b.other_controller_tracks > sets {
            notes.push(format!("{} lichtsporen voor andere Launchpads of MIDI-apparaten niet getoond", b.other_controller_tracks - sets));
        }
        if let Some((file, buttons)) = &b.apollo_merged {
            notes.push(format!("lichten van {buttons} knoppen uit het Apollo-project {file} (vooraf doorgerekend)"));
        }
        if b.lights_other_channels > 0 {
            notes.push(format!("{} lichtnoten op MIDI-kanaal 4–16 getoond als vaste kleur", b.lights_other_channels));
        }
        let resonator = |c: usize| b.resonator_clips.values().any(|g| g.contains(&c)) || b.delayed_clips.values().any(|&d| d == c);
        let generated = |c: usize| resonator(c) || b.iris_clips.contains(&c) || b.shaped_clips.contains(&c);
        let is_generated = |c: usize| generated(c) || b.layered.iter().any(|(&(src, _), &copy)| copy == c && generated(src));
        let lit = distinct_pads(p, |a| matches!(a, Action::StartLight { clip } if !is_generated(*clip)));
        let detail = format!("{originals} originele lichtbestanden op {lit} pads{}{}", if notes.is_empty() { "" } else { "; " }, notes.join("; "));
        r.area(AREA_LIGHTS, if notes.is_empty() { Level::Full } else { Level::Partial }, detail);
    }
    if b.midiext_shifted > 0 {
        r.issue(Severity::Warning, format!("{} MIDIext-lichten hebben een verschuiving (Shift); PadPlay speelt ze onverschoven", b.midiext_shifted));
    }
    if b.midiext_other > 0 {
        r.issue(Severity::Info, format!("{} MIDIext-lichten gebruiken een afspeelinstelling die PadPlay niet kent; ze spelen met de standaardinstelling", b.midiext_other));
    }
    if b.lights_flash_pulse > 0 {
        r.issue(
            Severity::Info,
            format!(
                "{} lichtnoten knipperen of pulseren (MIDI-kanaal 2 of 3, zoals de Launchpad in Programmer-modus). PadPlay bootst dat na op het projecttempo; de pulsvorm is benaderd en niet op hardware vergeleken",
                b.lights_flash_pulse
            ),
        );
    }
    if b.lights_unplaced_notes > 0 {
        r.issue(Severity::Info, format!("{} lichtgebeurtenissen gebruiken knoppen die op deze Launchpad-indeling geen bekende plek hebben en worden niet getoond", b.lights_unplaced_notes));
    }
    if b.racked_unplaced.0 > 0 {
        let notes: Vec<String> = b.racked_unplaced.1.iter().take(8).map(u8::to_string).collect();
        r.issue(
            Severity::Info,
            format!(
                "{} lichtnoot/-noten komen na een notenbewerking (toonhoogte, toonladder of akkoord in een rack na een lichtdevice) uit op een noot zonder knop op de Launchpad (noot {}) en zijn weggelaten; op de Mini MK3 lichten die nergens op",
                b.racked_unplaced.0,
                notes.join(", ")
            ),
        );
    }
    if b.resonator_untimed > 0 || b.resonator_timed > 0 {
        r.issue(
            Severity::Info,
            format!(
                "Resonator: {} golf/golven starten op het moment van hun noot (Arpeggiator of Note Length ervoor); {} starten bij indrukken omdat hun noot pas bij loslaten komt of de golf herhaalt",
                b.resonator_timed, b.resonator_untimed
            ),
        );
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
        Some(t) => r.area(AREA_AUTOPLAY, Level::Full, format!("Origineel arrangement met {} drukken en {} audioclips", t.notes.len(), t.audio.len())),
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
    if !b.reverb_compiled.is_empty() {
        fx.push(format!("{} Reverb(s) vooraf in de klank berekend, met staart (benaderd)", b.reverb_compiled.len()));
    }
    let count = |kind: &str| b.fx_place.values().filter(|(k, _)| *k == kind).count();
    if count("Delay") > 0 {
        fx.push(format!("{} Delay(s) vooraf in de klank berekend, met staart (benaderd)", count("Delay")));
    }
    if count("Saturator") > 0 {
        fx.push(format!("{} Saturator(s) per klank nagebootst (benaderd)", count("Saturator")));
    }
    let on_groups = b.fx_place.values().filter(|(_, p)| *p == "op de groep").count();
    if on_groups > 0 {
        fx.push(format!("{on_groups} effect(en) op groepssporen in de klanken van die groep (benaderd)"));
    }
    if !b.sends_compiled.is_empty() {
        fx.push(format!("{} hoorbare send(s) naar returns als parallelle stroom vooraf in de klank (benaderd)", b.sends_compiled.len()));
    }
    if b.sends_skipped > 0 {
        r.issue(Severity::Warning, format!("{} hoorbare send(s) niet nagebootst: van een return naar een andere return, of vanaf een spoor waarvan de fader of groep op −∞ staat", b.sends_skipped));
    }
    if b.flags.bus_compressors > 0 {
        fx.push(format!("{} Compressor(s) na het optellen nagebootst (benaderd)", b.flags.bus_compressors));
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
    if b.flags.automation_via_tempo > 0 {
        followed.push(format!("{} lijn(en) kiezen tussen Tempo Changers; het tempo volgt via de tempolijn van de master", b.flags.automation_via_tempo));
    }
    if !b.volume_followed.is_empty() {
        followed.push(format!("{} volumelijn(en) van audiosporen zitten als volumeverloop in de clips op de tijdlijn (lineair tussen de punten, benaderd)", b.volume_followed.len()));
    }
    if b.flags.automation_not_needed > 0 {
        followed.push(format!("{} lijn(en) sturen alleen iets dat PadPlay niet nodig heeft (Project Control-functie die uit staat of niet voor de Launchpad is)", b.flags.automation_not_needed));
    }
    let followed = followed.join("; ");
    match (automation, followed.is_empty()) {
        (0, true) => r.area(AREA_AUTOMATION, Level::Absent, "Geen automatisering"),
        (0, false) => r.area(AREA_AUTOMATION, Level::Full, followed),
        (n, true) => r.area(AREA_AUTOMATION, Level::None, format!("{n} automatiseringslijnen worden niet afgespeeld")),
        (n, false) => r.area(AREA_AUTOMATION, Level::Partial, format!("{followed}; {n} andere automatiseringslijnen niet")),
    }
    // Per lijn de parameter, het device en de plek: niets valt stil weg.
    if automation > 0 {
        let mut lines: Vec<&str> = automation_lines.iter().map(String::as_str).collect();
        lines.sort_unstable();
        lines.dedup();
        let more = if lines.len() > 12 { format!(" en {} meer", lines.len() - 12) } else { String::new() };
        lines.truncate(12);
        r.issue(Severity::Warning, format!("Niet afgespeelde automatisering: {}{more}", lines.join("; ")));
    }
    if b.select_failed > 0 {
        r.issue(Severity::Warning, format!("{} geautomatiseerde ketenkiezer(s) konden niet gevolgd worden; die racks klinken zoals opgeslagen", b.select_failed));
    }
    if b.flags.transpose_out_of_range {
        r.issue(Severity::Warning, "Sommige samples hebben een toonhoogte-instelling buiten het ondersteunde bereik van ±49 halve tonen");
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

    /// Zoals Alone: een Compressor op het audiospoor; drempel lineair, automatische makeup aan en
    /// een sidechain zonder bron (telt als uit). Een echte sidechain of de RMS-stand niet.
    #[test]
    fn track_compressor_becomes_a_bus_stage() {
        let comp = |model: u8, side: &str| {
            format!(
                r#"<Compressor2><On><Manual Value="true"/></On><Threshold><Manual Value="1"/></Threshold><Ratio><Manual Value="2"/></Ratio><Attack><Manual Value="2"/></Attack><Release><Manual Value="50"/></Release><Knee><Manual Value="6"/></Knee><Gain><Manual Value="0"/></Gain><DryWet><Manual Value="1"/></DryWet><GainCompensation><Manual Value="true"/></GainCompensation><Model><Manual Value="{model}"/></Model><SideChain><OnOff><Manual Value="true"/></OnOff><RoutedInput><Routable><Target Value="{side}"/></Routable></RoutedInput></SideChain></Compressor2>"#
            )
        };
        let set =
            |fx: String| format!(r#"<AudioTrack><DeviceChain><DeviceChain><Devices>{fx}</Devices></DeviceChain><Mixer><Volume><Manual Value="0.5"/></Volume></Mixer></DeviceChain></AudioTrack>"#);
        let limits = Limits::default();
        let none = HashSet::new();
        let xml = set(comp(0, "AudioIn/None"));
        let doc = Doc::parse(xml.as_bytes(), &limits).unwrap();
        let (stages, limiters, compressors) = bus_chain(&[doc.root()], &none);
        assert_eq!((limiters, compressors.len()), (0, 1));
        let p = stages[0].compressor.expect("compressor");
        assert_eq!((p.threshold_db, p.ratio, p.knee_db), (0.0, 2.0, 6.0));
        assert!((p.makeup_db - 0.375).abs() < 1e-4, "{}", p.makeup_db);
        // De fader van het spoor komt ná de compressor.
        assert_eq!(stages.last().map(|s| (s.gain, s.compressor.is_none())), Some((0.5, true)));
        for xml in [set(comp(1, "AudioIn/None")), set(comp(0, "AudioIn/Track.3/PostFxOut"))] {
            let doc = Doc::parse(xml.as_bytes(), &limits).unwrap();
            let (stages, _, compressors) = bus_chain(&[doc.root()], &none);
            assert!(compressors.is_empty() && stages.iter().all(|s| s.compressor.is_none()), "{xml}");
        }
    }

    /// Automatisering die niets stuurt wat PadPlay nodig heeft (Project Control-menu voor Video
    /// Palette) of die tussen ketens met alleen Tempo Changers kiest (het tempo volgt al via de
    /// master), telt als gevolgd.
    #[test]
    fn automation_lines_that_padplay_does_not_need_or_follows_elsewhere() {
        let changer = |n: u32| {
            format!(
                r#"<MidiEffectBranch><DeviceChain><MidiToMidiDeviceChain><Devices><MxDeviceMidiEffect Id="{n}"><PatchSlot><Value><MxDPatchRef><FileRef><RelativePath Value="Presets/Tempo Changer.amxd"/></FileRef></MxDPatchRef></Value></PatchSlot></MxDeviceMidiEffect></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let xml = format!(
            r#"<Ableton><MidiEffectGroupDevice><Branches>{}{}</Branches><MacroControls.0><AutomationTarget Id="11"/></MacroControls.0></MidiEffectGroupDevice><MidiEffectGroupDevice><Branches><MidiEffectBranch><DeviceChain><MidiToMidiDeviceChain><Devices><MidiPitcher/></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch></Branches><MacroControls.0><AutomationTarget Id="12"/></MacroControls.0></MidiEffectGroupDevice><MxDeviceMidiEffect><PatchSlot><Value><MxDPatchRef><FileRef><RelativePath Value="Project Control.amxd"/></FileRef></MxDPatchRef></Value></PatchSlot><ParameterList><MxDIntParameter><Name Value="umenu[10]"/><Timeable><AutomationTarget Id="13"/></Timeable></MxDIntParameter><MxDIntParameter><Name Value="umenu[8]"/><Timeable><AutomationTarget Id="14"/></Timeable></MxDIntParameter></ParameterList></MxDeviceMidiEffect></Ableton>"#,
            changer(1),
            changer(2)
        );
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let kind = |id, tempo| automation_kind(doc.root(), id, tempo);
        assert_eq!(kind("11", true), AutomationKind::ViaTempo);
        // Zonder tempolijn volgt het tempo nergens uit.
        assert_eq!(kind("11", false), AutomationKind::Other);
        assert_eq!(kind("12", true), AutomationKind::Other);
        assert_eq!(kind("13", true), AutomationKind::NotNeeded);
        // "Naar pagina"-trigger: dat doet wel iets.
        assert_eq!(kind("14", true), AutomationKind::Other);
        assert_eq!(kind("99", true), AutomationKind::Other);
    }

    #[test]
    fn arrangement_trims_audio_at_unwarped_pitch_and_constant_warp_rates() {
        let root = std::env::temp_dir().join(format!("padplay-arrangement-audio-{}", std::process::id()));
        write(&root, "song.wav", b"RIFF");
        let clip = |beat, flags: &str, position, markers: &str| {
            format!(
                r#"
            <AudioClip Time="{beat}"><CurrentStart Value="{beat}"/><CurrentEnd Value="8"/>{flags}
            <Loop><LoopStart Value="{position}"/><StartRelative Value="0"/></Loop>
            <SampleRef><FileRef><RelativePath Value="song.wav"/></FileRef>
            <DefaultSampleRate Value="48000"/><DefaultDuration Value="480000"/></SampleRef>{markers}</AudioClip>"#
            )
        };
        let warped = r#"<IsWarped Value="true"/>"#;
        let aligned = r#"<WarpMarkers><WarpMarker SecTime="0.5" BeatTime="2"/><WarpMarker SecTime="1.5" BeatTime="4"/></WarpMarkers>"#;
        let changing = r#"<WarpMarkers><WarpMarker SecTime="0.5" BeatTime="2"/><WarpMarker SecTime="1.5" BeatTime="4"/><WarpMarker SecTime="3" BeatTime="6"/></WarpMarkers>"#;
        let twice = r#"<WarpMarkers><WarpMarker SecTime="0.5" BeatTime="2"/><WarpMarker SecTime="2.5" BeatTime="4"/><WarpMarker SecTime="4.5" BeatTime="6"/></WarpMarkers>"#;
        let set = format!(
            "<Ableton><LiveSet><Tracks><AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{}{}{}{}{}{}
            </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>",
            clip(4, "", 1, ""),
            clip(6, warped, 3, aligned),
            clip(7, warped, 3, changing),
            clip(2, r#"<Disabled Value="true"/>"#, 0, ""),
            clip(7, r#"<PitchCoarse Value="12"/>"#, 1, ""),
            clip(5, r#"<IsWarped Value="true"/><WarpMode Value="3"/><PitchCoarse Value="-12"/>"#, 3, twice),
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Fixture.als").unwrap().project;
        assert!(p.report.status.can_play());
        // Alle clips spelen: ook die met wisselende markers (de clip gebruikt alleen het eerste
        // stuk, op het tempo van de Set).
        assert_eq!(p.report.area_level(AREA_AUDIO), Level::Full);
        let timeline = p.timeline(TimelineKind::Performance).unwrap();
        assert_eq!(
            timeline.audio,
            [
                TimelineAudio { beat: 0.0, len: 4.0, sample: 0 },
                TimelineAudio { beat: 1.0, len: 3.0, sample: 1 },
                TimelineAudio { beat: 2.0, len: 2.0, sample: 2 },
                TimelineAudio { beat: 3.0, len: 1.0, sample: 3 },
                TimelineAudio { beat: 3.0, len: 1.0, sample: 4 },
            ]
        );
        assert_eq!(
            p.samples.iter().map(|s| (s.start, s.end, s.transpose, s.render.is_some())).collect::<Vec<_>>(),
            [(48_000, 144_000, 0.0, false), (72_000, 216_000, 12.0, false), (48_000, 96_000, 0.0, false), (48_000, 72_000, 0.0, false), (48_000, 96_000, 12.0, false)]
        );
        assert!(p.validate().is_ok());
        assert_eq!(super::super::diagnose::simulate(&p, &root, false).autoplay_sounds, 5);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Warp op een ander tempo, een cliplus en een crossfade tussen twee clips: de klanken worden
    /// bij het laden vooraf gerenderd, met de lengte van het arrangement en de toon van de bron.
    #[test]
    fn warped_looped_and_crossfaded_arrangement_clips_are_rendered() {
        let root = std::env::temp_dir().join(format!("padplay-warp-render-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // 2 s sinus van 400 Hz, opgenomen "op 120" (de markers: 0,5 s per tel).
        let sine: Vec<f32> = (0..96_000).flat_map(|i| [((std::f64::consts::TAU * 400.0 * i as f64 / 48_000.0).sin() * 0.5) as f32; 2]).collect();
        crate::audio::engine::write_wav(&root.join("song.wav"), 48_000, &sine).unwrap();
        let markers = r#"<WarpMarkers><WarpMarker SecTime="0" BeatTime="0"/><WarpMarker SecTime="0.5" BeatTime="1"/></WarpMarkers>"#;
        let clip = |time: f64, end: f64, inner: &str| {
            format!(
                r#"<AudioClip Time="{time}"><CurrentStart Value="{time}"/><CurrentEnd Value="{end}"/>{inner}<IsWarped Value="true"/><SampleRef><FileRef><RelativePath Value="song.wav"/></FileRef><DefaultSampleRate Value="48000"/><DefaultDuration Value="96000"/></SampleRef>{markers}</AudioClip>"#
            )
        };
        let events = [
            // Complex op 90 BPM: 2 tellen = 1,333 s, toon blijft 400 Hz.
            clip(0.0, 2.0, r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><WarpMode Value="4"/>"#),
            // Lus van tel 0 tot 1, 3 tellen lang; daarna een clip met een crossfade ervoor.
            clip(4.0, 7.0, r#"<Loop><LoopStart Value="0"/><LoopEnd Value="1"/><StartRelative Value="0"/><LoopOn Value="true"/></Loop><WarpMode Value="3"/>"#),
            clip(7.0, 9.0, r#"<Loop><LoopStart Value="1"/><StartRelative Value="0"/></Loop><WarpMode Value="3"/><Fades><FadeInLength Value="0.5"/><CrossfadeInState Value="1"/></Fades>"#),
        ]
        .concat();
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><AudioTrack><Name><EffectiveName Value="Audio"/></Name><DeviceChain><DeviceChain><Devices/></DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{events}</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack></Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="90"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Warp.als").unwrap().project;
        assert!(p.validate().is_ok());
        let t = p.timeline(TimelineKind::Performance).unwrap();
        assert_eq!(t.audio.len(), 3);
        // De crossfade (een halve tel op 90 = 1/3 s) begint een kwart tel vóór de clipgrens.
        assert!((t.audio[2].beat - 6.75).abs() < 1e-9, "{:?}", t.audio);
        let dev = |name: &str| p.report.devices.iter().find(|d| d.name == name).map(|d| (d.support, d.count));
        assert_eq!(dev("Warp Complex (tijdrekken)"), Some((Support::Approximated, 1)), "{:?}", p.report.devices);
        assert_eq!(dev("Cliplus (arrangement)"), Some((Support::Approximated, 1)));
        assert_eq!(dev("Crossfade (arrangement)"), Some((Support::Approximated, 2)));
        assert_eq!(p.report.area_level(AREA_AUDIO), Level::Partial);
        // Zoals na het importeren: het bestand staat in de projectmap onder `assets/`.
        let file = &p.samples[0].file;
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::copy(root.join("song.wav"), root.join(file)).unwrap();
        let view = std::sync::Mutex::new(super::super::runtime::View::default());
        let waker: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        let sounds = super::super::runtime::load_sounds(&p, &root, 48_000, &view, &waker);
        assert!(view.lock().unwrap().samples_failed.is_empty(), "{:?}", view.lock().unwrap().samples_failed);
        let frames = |i: usize| sounds[t.audio[i].sample].as_ref().map(|s| s.end - s.start).unwrap();
        assert!((frames(0) as i64 - 64_000).abs() <= 2, "{}", frames(0));
        // Lus: 3 tellen op 90 = 2 s, plus de halve crossfade erna.
        assert!((frames(1) as i64 - 104_000).abs() <= 2, "{}", frames(1));
        let s = sounds[t.audio[0].sample].as_ref().unwrap();
        let left: Vec<f32> = s.buf[s.start * 2..s.end * 2].as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let crossings = left[4_000..60_000].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = crossings as f64 * 48_000.0 / 56_000.0;
        assert!((hz - 400.0).abs() < 5.0, "toon {hz}");
        // Re-Pitch op 90 in plaats van 120: drie kwart van de snelheid, dus 300 Hz.
        let s = sounds[t.audio[1].sample].as_ref().unwrap();
        let left: Vec<f32> = s.buf[s.start * 2..s.end * 2].as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let crossings = left[2_000..30_000].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = crossings as f64 * 48_000.0 / 28_000.0;
        assert!((hz - 300.0).abs() < 5.0, "toon {hz}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Zoals JY: een Reverb op een audiospoor met clips op de tijdlijn. De galm gaat vooraf in de
    /// klank van elke clip; een geautomatiseerde galm niet.
    #[test]
    fn track_reverb_reaches_the_arrangement_audio() {
        let root = std::env::temp_dir().join(format!("padplay-track-reverb-{}", std::process::id()));
        write(&root, "song.wav", b"RIFF");
        let clip = r#"<AudioClip Time="0"><CurrentStart Value="0"/><CurrentEnd Value="4"/><Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><SampleRef><FileRef><RelativePath Value="song.wav"/></FileRef><DefaultSampleRate Value="48000"/><DefaultDuration Value="480000"/></SampleRef></AudioClip>"#;
        let reverb =
            |automation: &str| format!(r#"<Reverb><On><Manual Value="true"/></On><DecayTime><Manual Value="1200"/>{automation}</DecayTime><MixDirect><Manual Value="0.55"/></MixDirect></Reverb>"#);
        let track = |name: &str, fx: &str| {
            format!(
                r#"<AudioTrack><Name><EffectiveName Value="{name}"/></Name><DeviceChain><DeviceChain><Devices>{fx}</Devices></DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>"#
            )
        };
        let automated = r#"<ArrangerAutomation><Events><FloatEvent Time="4" Value="3000"/></Events></ArrangerAutomation>"#;
        let set = format!(
            r#"<Ableton><LiveSet><Tracks>{}{}</Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#,
            track("Audio", &reverb("")),
            track("Moving", &reverb(automated))
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Reverb.als").unwrap().project;
        let mut reverbs: Vec<usize> = p.samples.iter().map(|s| s.reverb.len()).collect();
        reverbs.sort();
        assert_eq!(reverbs, [0, 1]);
        let wet = p.samples.iter().find_map(|s| s.reverb.first()).unwrap().wet;
        assert!((wet - 0.55).abs() < 1e-6);
        let dev = |name: &str| p.report.devices.iter().find(|d| d.name == name).map(|d| d.support);
        assert_eq!(dev("Reverb (op het spoor)"), Some(Support::Approximated), "{:?}", p.report.devices);
        assert_eq!(dev("Reverb"), Some(Support::Unsupported));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn master_tempo_automation_becomes_the_tempo_map_of_the_timelines() {
        let root = std::env::temp_dir().join(format!("padplay-tempo-map-{}", std::process::id()));
        write(&root, "song.wav", b"RIFF");
        let clip = r#"<AudioClip Time="4"><CurrentStart Value="4"/><CurrentEnd Value="20"/><Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><SampleRef><FileRef><RelativePath Value="song.wav"/></FileRef><DefaultSampleRate Value="48000"/><DefaultDuration Value="480000"/></SampleRef></AudioClip>"#;
        let changer = r#"<MxDeviceMidiEffect><On><Manual Value="true"/></On><PatchSlot><Value><MxDPatchRef><FileRef><RelativePath Value="Presets/Tempo Changer.amxd"/></FileRef></MxDPatchRef></Value></PatchSlot></MxDeviceMidiEffect>"#;
        // Zoals Save Yourself: opgeslagen op 155, het arrangement begint op 160 en springt op tel 12.
        let events = r#"<FloatEvent Time="-63072000" Value="160"/><FloatEvent Time="12" Value="160"/><FloatEvent Time="12" Value="155"/>"#;
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><AudioTrack><Name><EffectiveName Value="Audio"/></Name><DeviceChain><DeviceChain><Devices/></DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack><MidiTrack><Name><EffectiveName Value="Tempo"/></Name><DeviceChain><DeviceChain><Devices>{changer}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks><MasterTrack><AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value="8"/></EnvelopeTarget><Automation><Events>{events}</Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes><DeviceChain><Mixer><Tempo><Manual Value="155"/><AutomationTarget Id="8"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Tempo.als").unwrap().project;
        assert_eq!(p.bpm, 160.0, "vrij spelen begint op het tempo van het begin van het arrangement");
        let t = p.timeline(TimelineKind::Performance).expect("tijdlijn");
        // Verschoven met de oorsprong (de clip op tel 4): de sprong ligt nu op tel 8.
        assert_eq!(t.tempo, vec![TempoPoint { beat: -4.0, bpm: 160.0 }, TempoPoint { beat: 8.0, bpm: 160.0 }, TempoPoint { beat: 8.0, bpm: 155.0 }]);
        let map = t.tempo_map(p.bpm);
        assert!((map.seconds_at(10.0) - (8.0 * 60.0 / 160.0 + 2.0 * 60.0 / 155.0)).abs() < 1e-9);
        let dev = p.report.devices.iter().find(|d| d.name == "Tempo Changer").map(|d| d.support);
        assert_eq!(dev, Some(Support::Approximated), "{:?}", p.report.devices);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_flat_tempo_automation_leaves_the_timeline_on_a_fixed_tempo() {
        let env = (None, vec![(0.0, 128.0), (16.0, 128.0)]);
        assert!(tempo_points(&env, 0.0).is_empty());
        let jump = (Some(128.0), vec![(16.0, 128.0), (16.0, 140.0)]);
        assert_eq!(tempo_points(&jump, 4.0).len(), 3);
    }

    #[test]
    fn alternate_routes_audio_and_lights_without_moving_the_trigger_pad() {
        let root = std::env::temp_dir().join(format!("padplay-alternate-{}", std::process::id()));
        for file in ["a.wav", "b.wav"] {
            write(&root, file, b"RIFF");
        }
        let random = |chance| {
            format!(
                r#"<MidiRandom><Chance><Manual Value="{chance}"/></Chance><Choices><Manual Value="2"/></Choices><Scale><Manual Value="1"/></Scale><Sign><Manual Value="0"/></Sign><Alternate><Manual Value="true"/></Alternate></MidiRandom>"#
            )
        };
        let branch = |branch, chain, note, devices: &str| {
            format!(
                r#"<{branch}><ZoneSettings><KeyRange><Min Value="{note}"/><Max Value="{note}"/></KeyRange></ZoneSettings><DeviceChain><{chain}><Devices>{devices}</Devices></{chain}></DeviceChain></{branch}>"#
            )
        };
        for chance in [1.0, 0.5] {
            let set = mini_set("a.wav", "Lights/x.mid");
            let sample_rack = format!(
                "{0}<InstrumentGroupDevice><Branches>{1}{2}</Branches></InstrumentGroupDevice>",
                random(chance),
                branch("InstrumentBranch", "MidiToAudioDeviceChain", 60, &simpler("a.wav", 480)),
                branch("InstrumentBranch", "MidiToAudioDeviceChain", 61, &simpler("b.wav", 480))
            );
            let mut set = set.replace(&simpler("a.wav", 959), &sample_rack);
            let iris = mx("Iris", "", r#"{"table":[0,3,13,0,0],"Rate":[7],"Rate[2]":[1000],"live.text":[1],"live.text[1]":[0]}"#);
            let light_rack = format!("{}<MidiEffectGroupDevice><Branches>{}</Branches></MidiEffectGroupDevice>", random(chance), branch("MidiEffectBranch", "MidiToMidiDeviceChain", 37, &iris));
            let start = set.find("<MxDeviceMidiEffect>").unwrap();
            let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
            set.replace_range(start..end, &light_rack);
            let limits = Limits::default();
            let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
            let project = convert(&doc, &Resolver::new(&root), &limits, "Fixture.als").unwrap().project;
            let pad = project.binding(0, 36).unwrap();
            if chance == 1.0 {
                let [Action::Cycle { variants: audio }, Action::Cycle { variants: lights }] = pad.press.as_slice() else { panic!("{:?}", pad.press) };
                assert_eq!(audio, &[vec![Action::PlaySample { sample: 0 }], vec![Action::PlaySample { sample: 1 }]]);
                assert_eq!(lights, &[vec![], vec![Action::StartLight { clip: 0 }]]);
                assert_eq!(project.lights[0].events[0].note, 37);
                assert!(project.binding(0, 37).is_none());
            } else {
                assert_eq!(pad.press, [Action::PlaySample { sample: 0 }]);
                assert!(project.lights.is_empty());
                assert!(project.report.devices.iter().any(|d| d.name == "MidiRandom" && d.support == Support::Unsupported));
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn lightweight_reuses_a_midi_file_only_with_the_same_settings() {
        let root = std::env::temp_dir().join(format!("padplay-lightweight-{}", std::process::id()));
        write(&root, "Lights/shared.mid", &midifile::tests::build(&[(0, 0x90, 28, 12), (96, 0x80, 28, 0)]));
        let branch = |note, group| {
            let device = mx("Lightweight", "", &format!(r#"{{"umenu":[{group}]}}"#))
                .replace("<ParameterList>", r#"<MxDFullFileDrop><Name Value="live.drop[23]"/><FileRef><RelativePath Value="Lights/shared.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#);
            format!(
                r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{note}"/><Max Value="{note}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{device}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let set = format!(
            "<Ableton><LiveSet><Tracks><MidiTrack><DeviceChain><DeviceChain><Devices><MidiEffectGroupDevice><Branches>{}{}{}{}</Branches></MidiEffectGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>",
            branch(36, 0),
            branch(37, 1),
            branch(38, 1),
            branch(39, 9),
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Fixture.als").unwrap().project;
        assert_eq!(p.lights.len(), 2);
        assert_eq!(p.lights[0].choke_group, None);
        assert_eq!(p.lights[1].choke_group, Some(1));
        assert_eq!(p.lights[1].events[0].note, 28);
        assert_ne!(p.binding(0, 36).unwrap().press, p.binding(0, 37).unwrap().press);
        assert_eq!(p.binding(0, 37).unwrap().press, p.binding(0, 38).unwrap().press);
        assert!(p.binding(0, 39).is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    /// MIDI-kanaal 2 en 3 in een lichtbestand zijn knipperen en pulseren (Programmer-modus);
    /// kanaal 4 heeft geen betekenis op de Launchpad en blijft een vaste kleur, met een melding.
    #[test]
    fn light_file_channels_become_flash_and_pulse() {
        let root = std::env::temp_dir().join(format!("padplay-flash-{}", std::process::id()));
        write(&root, "Lights/fx.mid", &midifile::tests::build(&[(0, 0x90, 28, 5), (0, 0x91, 28, 21), (0, 0x92, 29, 45), (0, 0x93, 30, 9), (96, 0x81, 28, 0)]));
        let device = mx("Lightweight", "", r#"{"umenu":[0]}"#)
            .replace("<ParameterList>", r#"<MxDFullFileDrop><Name Value="live.drop[23]"/><FileRef><RelativePath Value="Lights/fx.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#);
        let set = format!("<Ableton><LiveSet><Tracks><MidiTrack><DeviceChain><DeviceChain><Devices>{device}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>");
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Flash.als").unwrap().project;
        let modes: Vec<_> = p.lights[0].events.iter().map(|e| (e.note, e.color, e.mode)).collect();
        assert_eq!(modes, [(28, 5, LightMode::Static), (28, 21, LightMode::Flash), (29, 45, LightMode::Pulse), (30, 9, LightMode::Static), (28, 0, LightMode::Flash)]);
        assert!(p.report.issues.iter().any(|i| i.text.starts_with("2 lichtnoten knipperen of pulseren")));
        assert!(p.report.areas.iter().any(|a| a.detail.contains("1 lichtnoten op MIDI-kanaal 4–16")));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Velocity en Note Length zoals in Bring Me Joy ("Color Arp"): instellingen via rackmacro's,
    /// ook via een macro die aan de macro van het buitenste rack hangt. Lightweight start alleen
    /// bij aanslag 127; een Velocity erachter kleurt de clip om; een gedempte keten doet niets.
    #[test]
    fn velocity_and_note_length_become_lights_through_rack_macros() {
        let root = std::env::temp_dir().join(format!("padplay-notefx-{}", std::process::id()));
        write(&root, "Lights/shared.mid", &midifile::tests::build(&[(0, 0x90, 28, 12), (96, 0x80, 28, 0)]));
        let on = r#"<On><Manual Value="true"/></On>"#;
        let mapped = |name: &str, manual: u8, cc: u8, lo: u8, hi: u8| {
            format!(
                r#"<{name}><Manual Value="{manual}"/><KeyMidi><Channel Value="16"/><NoteOrController Value="{cc}"/></KeyMidi><MidiControllerRange><Min Value="{lo}"/><Max Value="{hi}"/></MidiControllerRange></{name}>"#
            )
        };
        let length = |on_release: bool, cc: u8| {
            format!(
                r#"<MidiNoteLength>{on}<Mode><Manual Value="{on_release}"/></Mode><SyncState><Manual Value="true"/></SyncState>{}<Gate><Manual Value="100"/></Gate><DecayKeyScale><Manual Value="0"/></DecayKeyScale></MidiNoteLength>"#,
                mapped("SyncedLength", 4, cc, 1, 9)
            )
        };
        let velocity = |cc: u8| {
            format!(
                r#"<MidiVelocity>{on}<Mode><Manual Value="0"/></Mode><Operation><Manual Value="2"/></Operation>{}{}</MidiVelocity>"#,
                mapped("MaxOut", 127, cc, 0, 127),
                mapped("MinOut", 1, cc, 0, 127)
            )
        };
        let fixed = |mode: u8, hi: u8, lo: u8| {
            format!(
                r#"<MidiVelocity>{on}<Random><Manual Value="0"/></Random><Mode><Manual Value="{mode}"/></Mode><Operation><Manual Value="2"/></Operation><MaxOut><Manual Value="{hi}"/></MaxOut><MinOut><Manual Value="{lo}"/></MinOut><Range><Manual Value="127"/></Range><Lowest><Manual Value="1"/></Lowest></MidiVelocity>"#
            )
        };
        let branch = |(lo, hi): (u8, u8), speaker: bool, devices: &str| {
            format!(
                r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{lo}"/><Max Value="{hi}"/></KeyRange></ZoneSettings><MixerDevice><Speaker><Manual Value="{speaker}"/></Speaker></MixerDevice><DeviceChain><MidiToMidiDeviceChain><Devices>{devices}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let rack = |macros: &str, branches: &str| format!("<MidiEffectGroupDevice>{on}{macros}<Branches>{branches}</Branches></MidiEffectGroupDevice>");
        let lightweight = mx("Lightweight", "", r#"{"umenu":[0]}"#)
            .replace("<ParameterList>", r#"<MxDFullFileDrop><Name Value="live.drop[23]"/><FileRef><RelativePath Value="Lights/shared.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#);
        // Binnenste rack: macro 0 en 2 hangen aan dezelfde macro's van het buitenste rack.
        let inner = rack(
            &format!("{}{}", mapped("MacroControls.0", 0, 0, 0, 127), mapped("MacroControls.2", 0, 2, 0, 127)),
            &format!("{}{}", branch((0, 127), true, ""), branch((0, 127), true, &format!("{}{}", length(true, 0), velocity(2)))),
        );
        let arp = rack(
            r#"<MacroControls.0><Manual Value="30"/></MacroControls.0><MacroControls.1><Manual Value="5"/></MacroControls.1><MacroControls.2><Manual Value="9"/></MacroControls.2>"#,
            &branch((0, 127), true, &format!("{}{}{inner}", length(false, 0), velocity(1))),
        );
        let top = rack(
            "",
            &[
                branch((36, 36), true, &arp),
                branch((37, 37), true, &format!("{}{lightweight}", fixed(2, 100, 1))),
                branch((38, 38), true, &format!("{lightweight}{}", fixed(2, 13, 1))),
                branch((39, 39), true, &fixed(0, 3, 1)),
                branch((40, 40), false, &fixed(0, 3, 1)),
            ]
            .concat(),
        );
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><MidiTrack><Name><EffectiveName Value="Lights Channel"/></Name><DeviceChain><DeviceChain><Devices>{top}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Arp.als").unwrap().project;
        let events = |clip: usize| p.lights[clip].events.iter().map(|e| (e.tick, e.note, e.color)).collect::<Vec<_>>();
        // Rate 30 → index 1 + 30/127·8 ≈ 2,9 → 3 → een tel; kleuren 5 en 9 uit de macro's.
        let arp = p.binding(0, 36).unwrap();
        let [Action::StartLight { clip }] = arp.press[..] else { panic!("{:?}", arp.press) };
        assert_eq!(events(clip), [(0, 36, 5), (960, 36, 0), (960, 36, 9), (1920, 36, 0)]);
        assert!(arp.release.is_empty());
        // Aanslag 100 vóór Lightweight: de patch start alleen bij 127.
        assert!(p.binding(0, 37).is_none());
        // Velocity na Lightweight: kleur 12 wordt 13.
        let [Action::StartLight { clip }] = p.binding(0, 38).unwrap().press[..] else { panic!() };
        assert_eq!(events(clip), [(0, 28, 13), (96, 28, 0)]);
        // Alleen Velocity: lampje in kleur 3 zolang de knop vast is.
        let hold = p.binding(0, 39).unwrap();
        let [Action::StartLight { clip }] = hold.press[..] else { panic!() };
        assert_eq!(events(clip), [(0, 39, 3)]);
        assert_eq!(hold.release, [Action::StopLight { clip }]);
        // Gedempte keten: geen licht, en in het rapport niet nodig.
        assert!(p.binding(0, 40).is_none());
        let support = |name: &str| p.report.devices.iter().filter(|d| d.name == name).map(|d| d.support).collect::<Vec<_>>();
        assert_eq!(support("MidiNoteLength (licht)"), [Support::Approximated]);
        assert_eq!(support("MidiVelocity (licht)"), [Support::Approximated]);
        assert_eq!(support("MidiVelocity"), [Support::NotNeeded]);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Zoals Samuel Robinson en Bring Me Joy: een lichtbestand, daarna een notenrack met Velocity
    /// en Note Length. De noten van het lichtbestand gaan door het rack (keyrange per keten).
    #[test]
    fn a_note_rack_after_a_light_file_reshapes_its_notes() {
        let root = std::env::temp_dir().join(format!("padplay-racked-{}", std::process::id()));
        // Noot 28 (randknop) kleur 12 een tel lang, noot 36 (pad) kleur 5 een tel lang.
        write(&root, "Lights/a.mid", &midifile::tests::build(&[(0, 0x90, 28, 12), (0, 0x90, 36, 5), (96, 0x80, 28, 0), (96, 0x80, 36, 0)]));
        let on = r#"<On><Manual Value="true"/></On>"#;
        let length = format!(
            r#"<MidiNoteLength>{on}<Mode><Manual Value="false"/></Mode><SyncState><Manual Value="false"/></SyncState><TimeLength><Manual Value="250"/></TimeLength><Gate><Manual Value="100"/></Gate><DecayKeyScale><Manual Value="0"/></DecayKeyScale></MidiNoteLength>"#
        );
        let velocity = format!(
            r#"<MidiVelocity>{on}<Random><Manual Value="0"/></Random><Mode><Manual Value="2"/></Mode><Operation><Manual Value="2"/></Operation><MaxOut><Manual Value="21"/></MaxOut><MinOut><Manual Value="1"/></MinOut><Range><Manual Value="127"/></Range><Lowest><Manual Value="1"/></Lowest></MidiVelocity>"#
        );
        let branch = |(lo, hi): (u8, u8), devices: &str| {
            format!(
                r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{lo}"/><Max Value="{hi}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{devices}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
            )
        };
        let rack = |branches: &str| format!("<MidiEffectGroupDevice>{on}<Branches>{branches}</Branches></MidiEffectGroupDevice>");
        let lightweight = mx("Lightweight", "", r#"{"umenu":[0]}"#)
            .replace("<ParameterList>", r#"<MxDFullFileDrop><Name Value="live.drop[23]"/><FileRef><RelativePath Value="Lights/a.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#);
        // Alleen de pad-noten (36–99) gaan door het rack; daar wordt elke noot een halve tel en kleur 21.
        let shaper = rack(&branch((36, 99), &format!("{length}{velocity}")));
        let top = rack(&branch((38, 38), &format!("{lightweight}{shaper}")));
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><MidiTrack><Name><EffectiveName Value="Lights Channel"/></Name><DeviceChain><DeviceChain><Devices>{top}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Racked.als").unwrap().project;
        let [Action::StartLight { clip }] = p.binding(0, 38).unwrap().press[..] else { panic!("{:?}", p.binding(0, 38)) };
        let events: Vec<(u32, u8, u8)> = p.lights[clip].events.iter().map(|e| (e.tick, e.note, e.color)).collect();
        // 250 ms bij 120 BPM = een halve tel = 48 tikken; de randknop (28) valt buiten de keyrange.
        assert_eq!(events, [(0, 36, 21), (48, 36, 0)]);
        let support = |name: &str| p.report.devices.iter().filter(|d| d.name == name).map(|d| d.support).collect::<Vec<_>>();
        assert_eq!(support("MidiNoteLength (licht)"), [Support::Approximated]);
        assert_eq!(support("MidiVelocity (licht)"), [Support::Approximated]);
        let area = p.report.areas.iter().find(|a| a.name == AREA_LIGHTS).unwrap();
        assert!(area.detail.starts_with("1 originele lichtbestanden"), "{}", area.detail);
        assert!(area.detail.contains("door een notenrack"), "{}", area.detail);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Zoals Somebody: Note Length direct na een lichtbestand, zonder rack ertussen. Alle noten
    /// van het lichtbestand worden korter, ook de randknop; de kleuren blijven.
    #[test]
    fn a_note_length_right_after_a_light_file_shortens_its_notes() {
        let root = std::env::temp_dir().join(format!("padplay-lengthed-{}", std::process::id()));
        write(&root, "Lights/a.mid", &midifile::tests::build(&[(0, 0x90, 28, 12), (0, 0x90, 36, 5), (96, 0x80, 28, 0), (96, 0x80, 36, 0)]));
        let on = r#"<On><Manual Value="true"/></On>"#;
        let length = format!(
            r#"<MidiNoteLength>{on}<Mode><Manual Value="false"/></Mode><SyncState><Manual Value="false"/></SyncState><TimeLength><Manual Value="250"/></TimeLength><Gate><Manual Value="100"/></Gate><DecayKeyScale><Manual Value="0"/></DecayKeyScale></MidiNoteLength>"#
        );
        let lightweight = mx("Lightweight", "", r#"{"umenu":[0]}"#)
            .replace("<ParameterList>", r#"<MxDFullFileDrop><Name Value="live.drop[23]"/><FileRef><RelativePath Value="Lights/a.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#);
        let top = format!(
            r#"<MidiEffectGroupDevice>{on}<Branches><MidiEffectBranch><ZoneSettings><KeyRange><Min Value="38"/><Max Value="38"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{lightweight}{length}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch></Branches></MidiEffectGroupDevice>"#
        );
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><MidiTrack><Name><EffectiveName Value="Lights Channel"/></Name><DeviceChain><DeviceChain><Devices>{top}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Lengthed.als").unwrap().project;
        let [Action::StartLight { clip }] = p.binding(0, 38).unwrap().press[..] else { panic!("{:?}", p.binding(0, 38)) };
        let mut events: Vec<(u32, u8, u8)> = p.lights[clip].events.iter().map(|e| (e.tick, e.note, e.color)).collect();
        events.sort();
        assert_eq!(events, [(0, 28, 12), (0, 36, 5), (48, 28, 0), (48, 36, 0)]);
        let support = |name: &str| p.report.devices.iter().filter(|d| d.name == name).map(|d| d.support).collect::<Vec<_>>();
        assert_eq!(support("MidiNoteLength (licht)"), [Support::Approximated]);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Zoals Somebody: drie lichtsporen voor drie Launchpads. Alleen het spoor naar de eerste
    /// Launchpad speelt; de andere twee staan als één regel per spoor in het rapport.
    #[test]
    fn light_tracks_for_other_launchpads_are_reported_per_track() {
        let lightweight = mx("Lightweight", "", r#"{"umenu":[0]}"#);
        let track = |name: &str, port: &str| {
            format!(
                r#"<MidiTrack><Name><EffectiveName Value="{name}"/></Name><DeviceChain><MidiInputRouting><Target Value="MidiIn/External.Dev:Launchpad Pro/-1"/></MidiInputRouting><MidiOutputRouting><Target Value="MidiOut/External.Dev:{port}/5"/></MidiOutputRouting><DeviceChain><Devices>{lightweight}<MidiNoteLength><On><Manual Value="true"/></On></MidiNoteLength></Devices></DeviceChain></DeviceChain></MidiTrack>"#
            )
        };
        let set = format!(
            r#"<Ableton><LiveSet><Tracks>{}{}{}</Tracks><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#,
            track("Lights MM", "Launchpad Pro"),
            track("Lights MR", "Launchpad Pro 3"),
            track("Lights ML", "Launchpad Pro 2")
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let root = std::env::temp_dir();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Multi.als").unwrap().project;
        let lines: Vec<_> = p.report.devices.iter().filter(|d| d.name.starts_with("Lichtspoor")).map(|d| (d.name.as_str(), d.support)).collect();
        assert_eq!(lines, [("Lichtspoor Lights ML", Support::Unsupported), ("Lichtspoor Lights MR", Support::Unsupported)]);
        let note = &p.report.devices.iter().find(|d| d.name == "Lichtspoor Lights MR").unwrap().note;
        assert!(note.contains("een andere Launchpad (Launchpad Pro 3)") && note.contains("de 2 devices"), "{note}");
        // De Note Length van het hoofdspoor staat nog gewoon in het rapport, die van de andere niet.
        let lengths: usize = p.report.devices.iter().filter(|d| d.name.starts_with("MidiNoteLength")).map(|d| d.count).sum();
        assert_eq!(lengths, 1);
    }

    #[test]
    fn maker_named_light_tracks_share_routing_and_supply_pages() {
        let iris = |color| mx("Iris", "", &format!(r#"{{"table":[0,{color},0],"Rate":[7],"live.text":[0],"live.text[1]":[0]}}"#));
        let branch = |page, name, note, color| {
            format!(
                r#"<MidiEffectBranch><Name><EffectiveName Value="{name}"/></Name><BranchSelectorRange><Min Value="{page}"/><Max Value="{page}"/></BranchSelectorRange><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                mx("Grid Filter", "", &format!(r#"{{"Multi Sample Mode[3]":[0],"matrixctrl":[{note},8,1]}}"#)) + &iris(color)
            )
        };
        let track = |name, output, devices| {
            format!(
                r#"<MidiTrack><Name><EffectiveName Value="{name}"/></Name><DeviceChain><MidiInputRouting><Target Value="MidiIn/Track.36/TrackOut"/></MidiInputRouting><MidiOutputRouting><Target Value="{output}"/></MidiOutputRouting><DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></MidiTrack>"#
            )
        };
        let shared_output = "MidiOut/Track.37/TrackIn";
        let pages = format!("<MidiEffectGroupDevice><Branches>{}{}</Branches></MidiEffectGroupDevice>", branch(0, "Intro", 1, 5), branch(1, "Drop", 2, 13));
        let zone = |note, color| {
            format!(
                r#"<MidiEffectBranch><BranchSelectorRange><Min Value="0"/><Max Value="0"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="{note}"/><Max Value="{note}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                iris(color)
            )
        };
        let global = format!("<MidiEffectGroupDevice><Branches>{}{}</Branches></MidiEffectGroupDevice>", zone(38, 21), zone(39, 23));
        let doc = format!(
            "<Ableton><LiveSet><Tracks>{}{}{}{}{}</Tracks></LiveSet></Ableton>",
            track("Setup", shared_output, "<MxDeviceMidiEffect><MxDFullFileDrop/></MxDeviceMidiEffect>".into()),
            track("Pulse patterns", shared_output, pages),
            track("Accent overlay", shared_output, global),
            track("Other controller", "MidiOut/Track.38/TrackIn", iris(45)),
            track("Tutorial guide", shared_output, iris(53)),
        );
        let limits = Limits::default();
        let doc = Doc::parse(doc.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Original.als").unwrap().project;
        assert!(p.report.status.can_play());
        assert_eq!(p.pages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Intro", "Drop"]);
        let color = |page, note| {
            let b = p.binding(page, note)?;
            let Action::StartLight { clip } = b.press[0] else { return None };
            Some(p.lights[clip].events[0].color)
        };
        assert_eq!([color(0, 36), color(1, 37), color(0, 38), color(1, 38)], [Some(5), Some(13), Some(21), Some(21)]);
        assert_eq!([color(0, 39), color(1, 39)], [Some(23), Some(23)]);
        assert_eq!(p.bindings.len(), 6);
    }

    /// Twee lichtsporen met elk een eigen ketenkiezer en een andere automatisering: het eerste
    /// bepaalt de gedeelde pagina, het tweede wordt een paginagroep met zijn eigen wissels.
    /// Een spoor met dezelfde automatisering als het eerste blijft gedeeld.
    #[test]
    fn light_tracks_with_their_own_page_automation_become_page_groups() {
        let branch = |page, color| {
            format!(
                r#"<MidiEffectBranch><BranchSelectorRange><Min Value="{page}"/><Max Value="{page}"/></BranchSelectorRange><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                mx("Iris", "", &format!(r#"{{"table":[0,{color},0],"Rate":[7],"live.text":[0],"live.text[1]":[0]}}"#))
            )
        };
        let track = |name: &str, id: u32, colors: [u8; 2], events: &str| {
            format!(
                r#"<MidiTrack><Name><EffectiveName Value="{name}"/></Name><AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value="{id}"/></EnvelopeTarget><Automation><Events>{events}</Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes><DeviceChain><MidiInputRouting><Target Value="MidiIn/Track.36/TrackOut"/></MidiInputRouting><MidiOutputRouting><Target Value="MidiOut/Track.37/TrackIn"/></MidiOutputRouting><DeviceChain><Devices><MidiEffectGroupDevice><ChainSelector><AutomationTarget Id="{id}"/></ChainSelector><Branches>{}{}</Branches></MidiEffectGroupDevice></Devices></DeviceChain></DeviceChain></MidiTrack>"#,
                branch(0, colors[0]),
                branch(1, colors[1])
            )
        };
        let shared = r#"<FloatEvent Time="-63072000" Value="0"/><FloatEvent Time="4" Value="1"/>"#;
        let own = r#"<FloatEvent Time="-63072000" Value="1"/><FloatEvent Time="8" Value="0"/>"#;
        let doc = format!("<Ableton><LiveSet><Tracks>{}{}{}</Tracks></LiveSet></Ableton>", track("Basis", 10, [5, 13], shared), track("Accent", 20, [21, 45], own), track("Kopie", 30, [9, 9], shared));
        let limits = Limits::default();
        let doc = Doc::parse(doc.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Groups.als").unwrap().project;
        assert!(p.validate().is_ok());
        let colors = |bindings: &[Binding], page| -> Vec<u8> {
            let b = bindings.iter().find(|b| b.page == page && b.note == 36).unwrap();
            b.press.iter().filter_map(|a| if let Action::StartLight { clip } = a { Some(p.lights[*clip].events[0].color) } else { None }).collect()
        };
        assert_eq!([colors(&p.bindings, 0), colors(&p.bindings, 1)], [vec![5, 9], vec![13, 9]], "Basis en Kopie gedeeld");
        let [group] = &p.page_groups[..] else { panic!("één paginagroep verwacht: {:?}", p.page_groups) };
        assert_eq!(group.name, "Accent");
        assert_eq!((group.start_page, group.page_changes.clone()), (1, vec![PageChange { beat: 8.0, page: 0 }]));
        assert_eq!([colors(&group.bindings, 0), colors(&group.bindings, 1)], [vec![21], vec![45]]);
        assert!(p.report.issues.iter().any(|i| i.text.starts_with("Eigen pagina-automatisering op Accent")));
        assert!(!p.report.issues.iter().any(|i| i.text.contains("verschilt tussen sporen")));
    }

    #[test]
    fn iris_compiles_only_on_a_direct_light_route() {
        let iris = mx("Iris", "", r#"{"table":[0,3,13,0,0],"Rate":[7],"Rate[2]":[1000],"live.text":[1],"live.text[1]":[0]}"#);
        let set = mini_set("Samples/a.wav", "Lights/x.mid");
        let start = set.find("<MxDeviceMidiEffect>").unwrap();
        let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
        let limits = Limits::default();
        for preceding in ["", "<MidiScale/>"] {
            let mut set = set.clone();
            set.replace_range(start..end, &format!("{preceding}{iris}"));
            let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
            let project = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Iris.als").unwrap().project;
            if preceding.is_empty() {
                assert_eq!(project.lights.len(), 1);
                let clip = &project.lights[0];
                assert_eq!(clip.repeat_ticks, Some(960));
                assert_eq!(clip.events.iter().map(|e| (e.tick, e.note, e.color)).collect::<Vec<_>>(), [(0, 36, 3), (480, 36, 13), (960, 36, 0)]);
                assert!(project.report.devices.iter().any(|d| d.name == "Iris (direct)" && d.support == Support::Approximated));
            } else {
                assert!(project.lights.is_empty());
                assert!(project.report.devices.iter().any(|d| d.name == "Iris" && d.support == Support::Unsupported));
            }
        }
    }

    /// Een Velocity met Random vlak voor een Iris: de Iris leest van de aanslag alleen aan/uit,
    /// dus het licht is hetzelfde als zonder Velocity ("Niet nodig"). In de stand Gate kan de
    /// Velocity noten weglaten: dan niet.
    #[test]
    fn dynamic_velocity_before_iris_does_not_change_the_light() {
        let iris = mx("Iris", "", r#"{"table":[0,3,13,0,0],"Rate":[7],"Rate[2]":[1000],"live.text":[1],"live.text[1]":[0]}"#);
        let set = mini_set("Samples/a.wav", "Lights/x.mid");
        let start = set.find("<MxDeviceMidiEffect>").unwrap();
        let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
        let limits = Limits::default();
        // `Mode` 0 Clip, 1 Gate, 2 Fixed; `Operation` 1 (alleen loslaataanslag) laat de noot-aan met rust.
        let velocity = |mode: u8| {
            format!(
                r#"<MidiVelocity><On><Manual Value="true"/></On><Random><Manual Value="40"/></Random><Mode><Manual Value="{mode}"/></Mode><Operation><Manual Value="2"/></Operation></MidiVelocity>"#
            )
        };
        // Gate met het volle bereik laat bij aanslag 127 niets weg: dan volgt de gewone
        // (benaderde) Velocity-nabootsing, niet de Iris-uitzondering.
        for (mode, before_iris) in [(0, true), (2, true), (1, false)] {
            let mut set = set.clone();
            set.replace_range(start..end, &format!("{}<MidiPitcher/>{iris}", velocity(mode)));
            let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
            let project = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Iris.als").unwrap().project;
            let iris_ok = project.report.devices.iter().any(|d| d.name == "Iris (direct)");
            assert!(iris_ok, "Mode {mode}: {:?}", project.report.devices);
            let velocity_note = project.report.devices.iter().any(|d| d.name == "MidiVelocity (voor Iris)" && d.support == Support::NotNeeded);
            assert_eq!(velocity_note, before_iris, "{:?}", project.report.devices);
            {
                let clip = &project.lights[0];
                assert_eq!(clip.events.iter().map(|e| (e.tick, e.note, e.color)).collect::<Vec<_>>(), [(0, 36, 3), (480, 36, 13), (960, 36, 0)]);
            }
        }
    }

    /// Zoals Virtual Riot, pagina 7: Resonator v1.0 als laatste in een rack-keten, daarna een rack
    /// dat uit staat en een Iris. De Iris kleurt de golf; zonder Iris blijft het de eigen kleur.
    #[test]
    fn iris_after_a_rack_colors_the_resonator_wave_inside() {
        let input: Vec<String> = (0..128u8).map(|n| resonator::ripple_code(n).to_string()).collect();
        let output: Vec<String> = (0..128i16).map(|c| resonator::ripple_note(c).unwrap_or(0).to_string()).collect();
        let lines: String = (3..=11).filter(|i| *i != 7).map(|i| format!(r#""pictctrl[{i}]":[{}],"#, u8::from(i == 9))).collect();
        let blob = format!(r#"{{"table":[{}],"table[2]":[{}],{lines}"pictctrl[12]":[0],"pictctrl[15]":[0],"live.dial[1]":[50],"live.dial":[100]}}"#, input.join(","), output.join(","));
        let edges = r#"<MxDIntParameter><Name Value="live.text"/><Timeable><Manual Value="0"/></Timeable></MxDIntParameter>"#;
        let resonator = mx("Resonator v1.0", edges, &blob);
        let iris = mx("Iris", "", r#"{"table":[0,3,13,0,0],"Rate":[7],"Rate[2]":[1000],"live.text":[1],"live.text[1]":[0]}"#);
        let rack = format!(
            r#"<MidiEffectGroupDevice><On><Manual Value="true"/></On><Branches><MidiEffectBranch><DeviceChain><MidiToMidiDeviceChain><Devices>{resonator}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch></Branches></MidiEffectGroupDevice><MidiEffectGroupDevice><On><Manual Value="false"/></On></MidiEffectGroupDevice>"#
        );
        let set = mini_set("Samples/a.wav", "Lights/x.mid");
        let start = set.find("<MxDeviceMidiEffect>").unwrap();
        let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
        let limits = Limits::default();
        let mut colors = Vec::new();
        for after in [iris.as_str(), ""] {
            let mut set = set.clone();
            set.replace_range(start..end, &format!("{rack}{after}"));
            let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
            let p = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Ripple.als").unwrap().project;
            assert!(!p.lights.is_empty(), "golf verwacht");
            let mut c: Vec<u8> = p.lights.iter().flat_map(|l| l.events.iter().map(|e| e.color)).filter(|c| *c != 0).collect();
            c.sort_unstable();
            c.dedup();
            colors.push(c);
            if !after.is_empty() {
                assert!(p.report.devices.iter().any(|d| d.name == "Iris (direct)" && d.support == Support::Approximated), "{:?}", p.report.devices);
                assert!(!p.report.devices.iter().any(|d| d.name == "Iris" && d.support == Support::Unsupported));
            }
        }
        // Golfnoten van 100 ms, Iris-stap van 1000 ms: alleen de eerste Iris-kleur is te zien.
        assert_eq!(colors[0], [3], "kleurreeks van de Iris");
        assert_ne!(colors[0], colors[1]);
    }

    #[test]
    fn grid_filter_routes_only_selected_notes_to_resonator_301() {
        let grid = mx("Grid Filter", "", r#"{"Multi Sample Mode[3]":[0],"matrixctrl":[1,8,1.0]}"#);
        let mut params = String::new();
        for (name, value) in [
            ("AutoStep", 0),
            ("InputMode", 0),
            ("LPEdges", 0),
            ("NoteOffStyle", 0),
            ("NoteOnLoop", 0),
            ("NoteOnStyle", 0),
            ("TimeMode1", 0),
            ("TriggerMode", 0),
            ("live.text[40]", 1),
            ("live.text[42]", 1),
            ("ColourMode", 1),
            ("ColourSteps", 2),
            ("Steps", 2),
            ("TimeMode3sync", 1),
            ("TimeMode2sync", 2),
            ("live.numbox[33]", 3),
            ("live.numbox[21]", 13),
        ] {
            params.push_str(&format!(r#"<MxDIntParameter><Name Value="{name}"/><Timeable><Manual Value="{value}"/></Timeable></MxDIntParameter>"#));
        }
        let state = r#"{"Launchpad Position":[13],"Device":[0],"Left":[0],"Right":[1],"Up":[0],"Down":[0],"UpLeft":[0],"UpRight":[0],"DownLeft":[0],"DownRight":[0],"Square":[0],"Circle":[0],"SingleLED":[0],"pictctrl[16]":[0],"Diamond":[0]}"#;
        let resonator = mx("Resonator v3.0.1", &params, state);
        let limits = Limits::default();
        let mut set = mini_set("Samples/a.wav", "Lights/x.mid").replace("<KeyRange><Min Value=\"36\"/><Max Value=\"36\"/></KeyRange>", "<KeyRange><Min Value=\"36\"/><Max Value=\"37\"/></KeyRange>");
        let start = set.find("<MxDeviceMidiEffect>").unwrap();
        let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
        set.replace_range(start..end, &format!("{grid}{resonator}"));
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let project = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Grid.als").unwrap().project;
        assert_eq!(project.lights.len(), 1);
        assert!(project.bindings.iter().find(|b| b.note == 36).unwrap().press.contains(&Action::StartLight { clip: 0 }));
        assert!(project.bindings.iter().filter(|b| b.note == 37).all(|b| !b.press.iter().any(|a| matches!(a, Action::StartLight { .. }))));
        assert!(project.report.devices.iter().any(|d| d.name == "Grid Filter" && d.support == Support::Native));
        assert!(project.report.devices.iter().any(|d| d.name.starts_with("Resonator v3.0.1 ") && d.support == Support::Approximated));
        let clip = &project.lights[0];
        let events: Vec<_> = clip.events.iter().map(|e| (e.tick, e.note, e.color)).collect();
        assert_eq!(events, vec![(0, 36, 3), (12, 37, 3), (16, 36, 13), (28, 37, 13), (32, 36, 0), (44, 37, 0)]);
        let toggle = mx("Grid Filter", "", r#"{"Multi Sample Mode[3]":[1],"matrixctrl":[1,8,1.0]}"#);
        let toggled = set.replace(&grid, &toggle);
        let toggled = convert(&Doc::parse(toggled.as_bytes(), &limits).unwrap(), &Resolver::new(Path::new(".")), &limits, "Grid Toggle.als").unwrap().project;
        assert!(toggled.lights.is_empty());
        assert!(toggled.report.devices.iter().any(|d| d.name == "Grid Filter" && d.support == Support::Approximated));
        let malformed = Doc::parse(mx("Grid Filter", "", r#"{"Multi Sample Mode[3]":[0],"matrixctrl":[1,8]}"#).as_bytes(), &limits).unwrap();
        assert_eq!(kaskobi::grid_filter(malformed.root()), None);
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

    /// Reverb in de keten van een pad, en een Drum Rack in een pad (zoals Vize - Stars): de pad
    /// geeft C3 door aan de binnenste Drum Rack; de galm komt in de klank.
    #[test]
    fn pad_reverb_and_nested_drum_racks_reach_the_sound() {
        let reverb = r#"<Reverb><On><Manual Value="true"/></On><PreDelay><Manual Value="2.5"/></PreDelay><BandLowOn><Manual Value="true"/></BandLowOn><BandHighOn><Manual Value="false"/></BandHighOn><BandFreq><Manual Value="830"/></BandFreq><BandWidth><Manual Value="5.85"/></BandWidth><ShelfHighOn><Manual Value="true"/></ShelfHighOn><ShelfHiFreq><Manual Value="4500"/></ShelfHiFreq><ShelfHiGain><Manual Value="0.7"/></ShelfHiGain><DecayTime><Manual Value="796"/></DecayTime><RoomSize><Manual Value="100"/></RoomSize><StereoSeparation><Manual Value="100"/></StereoSeparation><MixDirect><Manual Value="0.119"/></MixDirect><FreezeOn><Manual Value="false"/></FreezeOn></Reverb>"#;
        let base = mini_set("Samples/a.wav", "Lights/x.mid");
        let start = base.find("<OriginalSimpler>").unwrap();
        let end = base.find("</OriginalSimpler>").unwrap() + "</OriginalSimpler>".len();
        let inner = format!("{}{reverb}", &base[start..end]);
        let nested = format!("<DrumGroupDevice><Branches>{}{}</Branches></DrumGroupDevice>", drum_branch(60, 0, &inner), drum_branch(61, 0, &base[start..end]));
        let set = format!("{}{nested}{}", &base[..start], &base[end..]);
        let dir = std::env::temp_dir().join(format!("padplay-rev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let c = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Rev.als").unwrap();
        let p = &c.project;
        // Alleen de binnenste pad op C3 klinkt (niet die op C#3), met de galm erin.
        assert_eq!(p.samples.len(), 1, "{:?}", p.samples);
        let r = &p.samples[0].reverb;
        assert_eq!(r.len(), 1);
        assert!((r[0].wet - 0.119).abs() < 1e-4 && (r[0].decay_ms - 796.0).abs() < 1e-3);
        assert!(r[0].in_lowcut.is_some_and(|f| (f - 830.0 / 2f32.powf(5.85 / 2.0)).abs() < 0.5) && r[0].in_hicut.is_none());
        assert_eq!(r[0].hi_shelf, Some((4500.0, 0.7)));
        let dev = |n: &str| p.report.devices.iter().find(|d| d.name == n).map(|d| d.support);
        assert_eq!(dev("Reverb (in de klank)"), Some(Support::Approximated));
        assert!(p.report.issues.iter().any(|i| i.text.contains("Drum Rack binnen een pad")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Een Reverb op het padspoor zelf, na het paginarack: elke pad krijgt de galm (buitenste laag).
    #[test]
    fn track_reverb_on_the_pad_track_reaches_every_pad() {
        let reverb = r#"<Reverb><On><Manual Value="true"/></On><DecayTime><Manual Value="2000"/></DecayTime><MixDirect><Manual Value="0.3"/></MixDirect></Reverb>"#;
        let base = mini_set("Samples/a.wav", "Lights/x.mid");
        let set = base.replacen("</InstrumentGroupDevice></Devices>", &format!("</InstrumentGroupDevice>{reverb}</Devices>"), 1);
        assert_ne!(set, base);
        let dir = std::env::temp_dir().join(format!("padplay-trackrev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "TrackRev.als").unwrap().project;
        assert_eq!(p.samples.len(), 1);
        assert_eq!(p.samples[0].reverb.len(), 1);
        assert!((p.samples[0].reverb[0].decay_ms - 2000.0).abs() < 1e-3);
        assert!(p.report.devices.iter().any(|d| d.name == "Reverb (op het spoor)" && d.support == Support::Approximated), "{:?}", p.report.devices);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live 11 Delay zoals in Worry! (preset "Dotted Eighth Note": sync-index 2 = 3 zestienden) en
    /// Simple Delay (`CrossDelay`) in ms; Freeze en automatisering vallen af.
    #[test]
    fn delay_devices_are_read_in_ms() {
        let none = HashSet::new();
        let live11 = |freeze: bool, extra: &str| {
            format!(
                r#"<Delay><On><Manual Value="true"/></On><DelayLine_Link><Manual Value="false"/></DelayLine_Link><DelayLine_PingPong><Manual Value="true"/></DelayLine_PingPong><DelayLine_SyncL><Manual Value="true"/></DelayLine_SyncL><DelayLine_SyncR><Manual Value="false"/></DelayLine_SyncR><DelayLine_TimeL><Manual Value="0.0221"/></DelayLine_TimeL><DelayLine_TimeR><Manual Value="0.0229"/>{extra}</DelayLine_TimeR><DelayLine_SyncedSixteenthL><Manual Value="2"/></DelayLine_SyncedSixteenthL><DelayLine_SyncedSixteenthR><Manual Value="2"/></DelayLine_SyncedSixteenthR><DelayLine_OffsetL><Manual Value="0"/></DelayLine_OffsetL><Feedback><Manual Value="0.21"/></Feedback><Freeze><Manual Value="{freeze}"/></Freeze><Filter_On><Manual Value="true"/></Filter_On><Filter_Frequency><Manual Value="1000"/></Filter_Frequency><Filter_Bandwidth><Manual Value="8"/></Filter_Bandwidth><DryWet><Manual Value="1"/></DryWet></Delay>"#
            )
        };
        let parse = |xml: &str| {
            let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
            delay_device(doc.root(), 120.0, &none)
        };
        let p = parse(&live11(false, "")).expect("delay");
        // Links: 3 zestienden bij 120 BPM = 375 ms; rechts vrij: 0,0229 s.
        assert!((p.time_ms[0] - 375.0).abs() < 1e-3 && (p.time_ms[1] - 22.9).abs() < 1e-3, "{p:?}");
        assert!((p.feedback - 0.21).abs() < 1e-6 && p.wet == 1.0 && p.ping_pong);
        let (lo, hi) = p.filter.unwrap();
        assert!((lo - 62.5).abs() < 0.01 && (hi - 16_000.0).abs() < 0.5, "{lo} {hi}");
        assert!(parse(&live11(true, "")).is_none(), "Freeze");
        assert!(parse(&live11(false, r#"<ArrangerAutomation><Events><FloatEvent Time="4" Value="0.5"/></Events></ArrangerAutomation>"#)).is_none(), "automatisering");
        let simple = r#"<CrossDelay><On><Manual Value="true"/></On><Linked><Manual Value="true"/></Linked><SyncModeLeft><Manual Value="false"/></SyncModeLeft><BeatDelayEnumL><Manual Value="2"/></BeatDelayEnumL><MsDelayLeft><Manual Value="250"/></MsDelayLeft><SyncModeRight><Manual Value="true"/></SyncModeRight><Feedback><Manual Value="0.4"/></Feedback><DryWet><Manual Value="0.3"/></DryWet></CrossDelay>"#;
        let p = parse(simple).expect("simple delay");
        assert_eq!(p.time_ms, [250.0, 250.0], "gekoppeld: rechts = links");
        assert!(!p.ping_pong && p.filter.is_none() && (p.wet - 0.3).abs() < 1e-6);
    }

    /// Hoorbare sends van het padspoor naar twee returns (galm + delay; utility op de tweede): elke
    /// klank krijgt een splitsing met de droge tak en een tak per return. Een return zonder
    /// hoorbare send blijft "niet nodig".
    #[test]
    fn audible_sends_become_parallel_branches_in_the_sound() {
        let reverb = r#"<Reverb><On><Manual Value="true"/></On><DecayTime><Manual Value="1500"/></DecayTime><MixDirect><Manual Value="1"/></MixDirect></Reverb>"#;
        let delay = r#"<CrossDelay><On><Manual Value="true"/></On><Linked><Manual Value="true"/></Linked><SyncModeLeft><Manual Value="false"/></SyncModeLeft><MsDelayLeft><Manual Value="250"/></MsDelayLeft><Feedback><Manual Value="0.4"/></Feedback><DryWet><Manual Value="1"/></DryWet></CrossDelay>"#;
        let util = r#"<StereoGain><On><Manual Value="true"/></On><Gain><Manual Value="0.5"/></Gain></StereoGain>"#;
        let ret = |name: &str, fx: &str, vol: f64, pan: f64| {
            format!(
                r#"<ReturnTrack><Name><EffectiveName Value="{name}"/></Name><DeviceChain><Mixer><Volume><Manual Value="{vol}"/></Volume><Pan><Manual Value="{pan}"/></Pan></Mixer><DeviceChain><Devices>{fx}</Devices></DeviceChain></DeviceChain></ReturnTrack>"#
            )
        };
        let send = |v: f64| format!(r#"<TrackSendHolder><Send><Manual Value="{v}"/></Send><Active Value="true"/></TrackSendHolder>"#);
        let set = |pre: bool| {
            mini_set("Samples/a.wav", "Lights/x.mid")
                .replace(
                    r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain>"#,
                    &format!(
                        r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name><DeviceChain><Mixer><Volume><Manual Value="0.5"/></Volume><Sends>{}{}{}</Sends></Mixer>"#,
                        send(0.5),
                        send(0.25),
                        send(0.0003162277571)
                    ),
                )
                .replace(
                    "</Tracks>",
                    &format!(
                        "{}{}{}</Tracks><SendsPre><SendPreBool Value=\"{pre}\"/><SendPreBool Value=\"false\"/><SendPreBool Value=\"false\"/></SendsPre>",
                        ret("A-Reverb", reverb, 1.0, 0.0),
                        ret("B-Delay", &format!("{delay}{util}"), 0.8, 0.5),
                        ret("C-Reverb", reverb, 1.0, 0.0)
                    ),
                )
        };
        let dir = std::env::temp_dir().join(format!("padplay-sends-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        for pre in [false, true] {
            let doc = Doc::parse(set(pre).as_bytes(), &Limits::default()).unwrap();
            let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Sends.als").unwrap().project;
            assert_eq!(p.samples.len(), 1);
            let [SoundFx::Split(branches)] = p.samples[0].fx.as_slice() else { panic!("{:?}", p.samples[0].fx) };
            assert_eq!(branches.len(), 3, "droog + twee hoorbare sends");
            assert!(branches[0].chain.is_empty() && branches[0].level == 1.0);
            // De fader (0,5) zit in de bus. Na de fader: send × return, door de fader gedeeld;
            // vóór de fader (alleen return A): send × return / fader.
            let a = if pre { 0.5 / 0.5 } else { 0.5 };
            assert!((branches[1].level - a).abs() < 1e-6, "{}", branches[1].level);
            assert!(matches!(branches[1].chain.as_slice(), [SoundFx::Reverb(r)] if (r.decay_ms - 1500.0).abs() < 1e-3));
            assert!((branches[2].level - 0.25 * 0.8).abs() < 1e-6 && branches[2].pan == 0.5);
            assert!(matches!(branches[2].chain.as_slice(), [SoundFx::Delay(d), SoundFx::Gain(g)] if d.time_ms == [250.0, 250.0] && *g == 0.5));
            let dev = |n: &str| p.report.devices.iter().filter(|d| d.name == n).map(|d| d.support).collect::<Vec<_>>();
            assert_eq!(dev("Reverb (return met send)"), [Support::Approximated], "{:?}", p.report.devices);
            assert_eq!(dev("Reverb (return)"), [Support::NotNeeded], "return C zonder hoorbare send");
            assert_eq!(dev("CrossDelay (return met send)"), [Support::Approximated]);
            assert_eq!(dev("Utility (return met send)"), [Support::Approximated]);
            let fx = p.report.areas.iter().find(|a| a.name == AREA_AUDIO_FX).unwrap();
            assert!(fx.detail.contains("2 hoorbare send"), "{}", fx.detail);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Een audiospoor op de tijdlijn in een groep: Delay op het spoor, volume-automatisering van de
    /// fader, en galm plus EQ op de groep; de groep stuurt ook naar een return.
    #[test]
    fn group_effects_and_fader_automation_reach_the_arrangement_audio() {
        let root = std::env::temp_dir().join(format!("padplay-group-fx-{}", std::process::id()));
        write(&root, "song.wav", b"RIFF");
        let clip = r#"<AudioClip Time="0"><CurrentStart Value="0"/><CurrentEnd Value="4"/><Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><SampleRef><FileRef><RelativePath Value="song.wav"/></FileRef><DefaultSampleRate Value="48000"/><DefaultDuration Value="480000"/></SampleRef></AudioClip>"#;
        let delay = r#"<CrossDelay><On><Manual Value="true"/></On><Linked><Manual Value="true"/></Linked><SyncModeLeft><Manual Value="true"/></SyncModeLeft><BeatDelayEnumL><Manual Value="3"/></BeatDelayEnumL><Feedback><Manual Value="0.3"/></Feedback><DryWet><Manual Value="0.5"/></DryWet></CrossDelay>"#;
        let reverb = r#"<Reverb><On><Manual Value="true"/></On><DecayTime><Manual Value="900"/></DecayTime><MixDirect><Manual Value="0.25"/></MixDirect></Reverb>"#;
        let eq = r#"<Eq8><On><Manual Value="true"/></On><Mode_global Value="0"/><Bands.0><ParameterA><IsOn><Manual Value="true"/></IsOn><Mode><Manual Value="3"/></Mode><Freq><Manual Value="1000"/></Freq><Gain><Manual Value="3"/></Gain><Q><Manual Value="1"/></Q></ParameterA></Bands.0></Eq8>"#;
        let chorus = r#"<Chorus2><On><Manual Value="true"/></On></Chorus2>"#;
        let envelope = r#"<AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value="77"/></EnvelopeTarget><Automation><Events><FloatEvent Time="-63072000" Value="0.5"/><FloatEvent Time="2" Value="0.5"/><FloatEvent Time="4" Value="0.25"/></Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes>"#;
        let set = format!(
            r#"<Ableton><LiveSet><Tracks><GroupTrack Id="9"><Name><EffectiveName Value="Groep"/></Name><TrackGroupId Value="-1"/><DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Sends><TrackSendHolder><Send><Manual Value="0.5"/></Send><Active Value="true"/></TrackSendHolder></Sends></Mixer><DeviceChain><Devices>{reverb}{eq}{chorus}</Devices></DeviceChain></DeviceChain></GroupTrack><AudioTrack><Name><EffectiveName Value="Zang"/></Name><TrackGroupId Value="9"/>{envelope}<DeviceChain><Mixer><Volume><Manual Value="0.5"/><AutomationTarget Id="77"/></Volume></Mixer><DeviceChain><Devices>{delay}</Devices></DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack><ReturnTrack><Name><EffectiveName Value="A"/></Name><DeviceChain><Mixer><Volume><Manual Value="1"/></Volume></Mixer><DeviceChain><Devices>{reverb}</Devices></DeviceChain></DeviceChain></ReturnTrack></Tracks><SendsPre><SendPreBool Value="false"/></SendsPre><MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack></LiveSet></Ableton>"#
        );
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let p = convert(&doc, &Resolver::new(&root), &limits, "Groep.als").unwrap().project;
        assert_eq!(p.samples.len(), 1);
        let fx = &p.samples[0].fx;
        // Delay van het spoor (3 → 4 zestienden = 500 ms), dan het faderverloop (0,5 → 0,25 tussen
        // tel 2 en 4 = 1 s en 2 s), dan de groep: galm en EQ; de send van de groep tapt daarna af
        // (droge tak leeg, want er is geen groep meer eromheen).
        let [SoundFx::Delay(d), SoundFx::GainEnvelope(env), SoundFx::Reverb(r), SoundFx::Eq(_), SoundFx::Split(branches)] = fx.as_slice() else { panic!("{fx:?}") };
        assert_eq!(d.time_ms, [500.0, 500.0]);
        assert_eq!(env.as_slice(), [(0.0, 1.0), (1.0, 1.0), (2.0, 0.5)]);
        assert!((r.decay_ms - 900.0).abs() < 1e-3);
        assert!(branches[0].chain.is_empty() && branches[0].level == 1.0);
        assert!(matches!(branches[1].chain.as_slice(), [SoundFx::Reverb(_)]) && (branches[1].level - 0.5).abs() < 1e-6);
        let dev = |n: &str| p.report.devices.iter().find(|d| d.name == n).map(|d| (d.support, d.note.clone()));
        assert_eq!(dev("Reverb (op de groep)").map(|d| d.0), Some(Support::Approximated), "{:?}", p.report.devices);
        assert_eq!(dev("CrossDelay (op het spoor)").map(|d| d.0), Some(Support::Approximated));
        assert_eq!(dev("Reverb (return met send)").map(|d| d.0), Some(Support::Approximated));
        let chorus = dev("Chorus2").expect("chorus gemeld");
        assert!(chorus.0 == Support::Unsupported && chorus.1.contains("LFO"), "{chorus:?}");
        // De volumelijn telt als gevolgd.
        let auto = p.report.areas.iter().find(|a| a.name == AREA_AUTOMATION).unwrap();
        assert!(auto.detail.contains("1 volumelijn"), "{}", auto.detail);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Delay en Saturator in de keten van een pad komen vooraf in de klank; een Saturator met
    /// Sinoid Fold wordt eerlijk niet ondersteund.
    #[test]
    fn pad_delay_and_saturator_reach_the_sound() {
        let sat = |kind: u8| {
            format!(
                r#"<Saturator><On><Manual Value="true"/></On><PreDrive><Manual Value="6"/></PreDrive><Type><Manual Value="{kind}"/></Type><PostDrive><Manual Value="-3"/></PostDrive><DryWet><Manual Value="1"/></DryWet></Saturator>"#
            )
        };
        let delay = r#"<CrossDelay><On><Manual Value="true"/></On><Linked><Manual Value="true"/></Linked><SyncModeLeft><Manual Value="false"/></SyncModeLeft><MsDelayLeft><Manual Value="100"/></MsDelayLeft><Feedback><Manual Value="0.2"/></Feedback><DryWet><Manual Value="0.4"/></DryWet></CrossDelay>"#;
        let dir = std::env::temp_dir().join(format!("padplay-padfx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        for kind in [0u8, 4] {
            let set = mini_set("Samples/a.wav", "Lights/x.mid").replacen("</OriginalSimpler>", &format!("</OriginalSimpler>{}{delay}", sat(kind)), 1);
            let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
            let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "PadFx.als").unwrap().project;
            let fx = &p.samples[0].fx;
            let dev = |n: &str| p.report.devices.iter().find(|d| d.name == n).map(|d| d.support);
            assert_eq!(dev("CrossDelay (in de klank)"), Some(Support::Approximated), "{:?}", p.report.devices);
            if kind == 0 {
                assert!(matches!(fx.as_slice(), [SoundFx::Saturator(s), SoundFx::Delay(d)] if !s.hard && s.drive_db == 6.0 && s.output_db == -3.0 && d.time_ms == [100.0, 100.0]), "{fx:?}");
                assert_eq!(dev("Saturator (in de klank)"), Some(Support::Approximated));
            } else {
                assert!(matches!(fx.as_slice(), [SoundFx::Delay(_)]), "{fx:?}");
                assert_eq!(dev("Saturator"), Some(Support::Unsupported));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Een vaste Auto Filter in een pad (Everybody Hates Me): laagdoorlaat 24 dB op noot 105,79
    /// (≈ 3,7 kHz) wordt twee EQ-stappen; een uitgezette Compressor is "niet nodig".
    #[test]
    fn static_auto_filter_becomes_a_filter_in_the_sound() {
        let af = r#"<AutoFilter><On><Manual Value="true"/></On><FilterType><Manual Value="0"/></FilterType><CircuitLpHp><Manual Value="0"/></CircuitLpHp><Slope><Manual Value="true"/></Slope><Cutoff><Manual Value="105.793648"/></Cutoff><Resonance><Manual Value="0"/></Resonance><Drive><Manual Value="0"/></Drive><ModHub><Manual Value="0"/></ModHub><LfoAmount><Manual Value="0"/></LfoAmount></AutoFilter>"#;
        let comp = r#"<Compressor2><On><Manual Value="false"/></On></Compressor2>"#;
        let set = mini_set("Samples/a.wav", "Lights/x.mid").replacen("<OriginalSimpler>", &format!("{af}{comp}<OriginalSimpler>"), 1);
        let dir = std::env::temp_dir().join(format!("padplay-af-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let c = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Af.als").unwrap();
        let p = &c.project;
        let eq = &p.samples[0].eq;
        assert_eq!(eq.len(), 1);
        assert_eq!(eq[0].bands.len(), 2);
        assert!(eq[0].bands.iter().all(|b| b.mode == 6 && (b.freq - 3684.0).abs() < 5.0), "{:?}", eq[0].bands);
        let dev = |n: &str| p.report.devices.iter().find(|d| d.name == n).map(|d| d.support);
        assert_eq!(dev("AutoFilter (vast)"), Some(Support::Approximated));
        assert_eq!(dev("Compressor2 (uit)"), Some(Support::NotNeeded));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Een Drum-Rack-pad op "All Notes" met een Drum Rack erin (Vize - Stars, pagina 5–8): de
    /// pads van de binnenste rack worden de echte pads.
    #[test]
    fn multi_in_note_mode_cycles_through_the_inner_drum_pads_and_multi_reset_resets() {
        let inner =
            |a: u8, b: u8| format!("<DrumGroupDevice><Branches>{}{}</Branches></DrumGroupDevice>", drum_branch(a, 0, &simpler("Samples/a.wav", 99)), drum_branch(b, 0, &simpler("Samples/b.wav", 99)));
        let multi = |count: u8, mode: u8| mx("Multi", "", &format!(r#"{{"live.numbox":[{count}],"live.text":[{mode}]}}"#));
        let pitch = r#"<MidiPitcher><On><Manual Value="true"/></On><Pitch><Manual Value="-1"/></Pitch><Lowest><Manual Value="0"/></Lowest><Range><Manual Value="127"/></Range></MidiPitcher>"#;
        let pads = [
            drum_branch(36, 0, &format!("{}{}", multi(2, 0), inner(60, 61))),
            // Zoals Alone: Multi → Pitch −1 → Drum Rack.
            drum_branch(37, 0, &format!("{}{pitch}{}", multi(2, 0), inner(59, 60))),
            // Macro-stand: niet nagebootst, de pad speelt zoals opgeslagen.
            drum_branch(38, 0, &format!("{}{}", multi(2, 1), inner(60, 61))),
            drum_branch(39, 0, &mx("Multi Reset", "", "{}")),
        ]
        .concat();
        let base = mini_set("Samples/a.wav", "Lights/x.mid");
        let set = base.replace(&drum_branch(36, 0, &simpler("Samples/a.wav", 959)), &pads);
        assert_ne!(set, base);
        let dir = std::env::temp_dir().join(format!("padplay-multinote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Samples/b.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Multi.als").unwrap().project;
        let file = |a: &Action| match a {
            Action::PlaySample { sample } => p.samples[*sample].file.clone(),
            other => panic!("{other:?}"),
        };
        for note in [36, 37] {
            let [Action::Cycle { variants }] = p.binding(0, note).unwrap().press.as_slice() else { panic!("{:?}", p.binding(0, note)) };
            let files: Vec<String> = variants.iter().map(|v| file(&v[0])).collect();
            assert_eq!(files.len(), 2);
            assert!(files[0].ends_with("a.wav") && files[1].ends_with("b.wav"), "noot {note}: {files:?}");
        }
        assert!(!p.binding(0, 38).is_some_and(|b| b.press.iter().any(|a| matches!(a, Action::Cycle { .. }))));
        assert!(p.controls.iter().any(|c| c.note == 39 && c.reset_cycles && !c.stop_lights));
        let dev = |name: &str| p.report.devices.iter().find(|d| d.name == name).map(|d| (d.support, d.count));
        assert_eq!(dev("Multi (Note)"), Some((Support::Approximated, 2)));
        assert_eq!(dev("Multi"), Some((Support::Unsupported, 1)));
        assert_eq!(dev("MidiPitcher (vóór klanken)"), Some((Support::Approximated, 1)));
        assert_eq!(dev("Multi Reset").map(|d| d.0), Some(Support::Approximated));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apollo_connector_takes_its_lights_from_the_approj_next_to_the_set() {
        use super::super::apollo::tests as ap;
        let base = mini_set("Samples/a.wav", "Lights/x.mid");
        let set =
            base.replace(&drum_branch(36, 0, &simpler("Samples/a.wav", 959)), &format!("{}{}", drum_branch(36, 0, &simpler("Samples/a.wav", 959)), drum_branch(37, 0, &simpler("Samples/a.wav", 959))));
        // De Connector bovenaan het padspoor, vóór het paginarack.
        let set = set.replacen("<Devices>", &format!("<Devices>{}", mx("Apollo Connector v3.1", "", "{}")), 1);
        let dir = std::env::temp_dir().join(format!("padplay-apollo-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let without = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Show.als").unwrap().project;
        assert_eq!(without.report.devices.iter().find(|d| d.name == "Apollo Connector v3.1").map(|d| d.support), Some(Support::Unsupported));
        // Apollo-knop 11 is padnoot 36 (linksonder).
        let red = [63, 0, 0];
        write(&dir, "Show.approj", &ap::project(120, &[ap::key_filter(&[11]), ap::pattern(&[(100, vec![(11, red)])], false)]));
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Show.als").unwrap().project;
        let note = crate::device::Pad::from_index(11).and_then(super::super::layout::pad_to_note).unwrap();
        let b = p.binding(0, note).unwrap();
        assert!(matches!(b.press.first(), Some(Action::PlaySample { .. })), "klank blijft eerst: {:?}", b.press);
        let Some(Action::StartLight { clip }) = b.press.last() else { panic!("geen Apollo-licht: {:?}", b.press) };
        assert!(p.lights[*clip].events.iter().any(|e| e.rgb == Some(red)));
        assert_eq!(p.report.devices.iter().find(|d| d.name == "Apollo Connector v3.1").map(|d| d.support), Some(Support::Approximated));
        assert!(p.report.devices.iter().any(|d| d.name == "Pattern (Apollo)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zoals Worry!: geen Apollo Connector, maar een MIDI-spoor dat de noten naar een externe poort
    /// (Apollo's "Launchpad Open") stuurt, met een .approj naast de Set.
    #[test]
    fn midi_track_to_an_external_port_takes_the_lights_from_the_approj() {
        use super::super::apollo::tests as ap;
        let route = r#"<MidiTrack><Name><EffectiveName Value="1-MIDI"/></Name><DeviceChain><MidiOutputRouting><Target Value="MidiOut/External.Dev:Launchpad Open 2/15"/></MidiOutputRouting><DeviceChain><Devices><MidiVelocity><On><Manual Value="true"/></On></MidiVelocity></Devices></DeviceChain></DeviceChain></MidiTrack>"#;
        let set = mini_set("Samples/a.wav", "Lights/x.mid").replace("</Tracks>", &format!("{route}</Tracks>"));
        let dir = std::env::temp_dir().join(format!("padplay-apollo-route-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let name = "Apollo-route (spoor 1-MIDI naar Launchpad Open 2)";
        // Zonder .approj: niets van Apollo, en de Velocity is gewoon een device op een los spoor.
        let without = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Show.als").unwrap().project;
        assert!(!without.report.devices.iter().any(|d| d.name == name));
        let red = [63, 0, 0];
        write(&dir, "Show.approj", &ap::project(120, &[ap::key_filter(&[11]), ap::pattern(&[(100, vec![(11, red)])], false)]));
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "Show.als").unwrap().project;
        let note = crate::device::Pad::from_index(11).and_then(super::super::layout::pad_to_note).unwrap();
        let b = p.binding(0, note).unwrap();
        let Some(Action::StartLight { clip }) = b.press.last() else { panic!("geen Apollo-licht: {:?}", b.press) };
        assert!(p.lights[*clip].events.iter().any(|e| e.rgb == Some(red)));
        let d = p.report.devices.iter().find(|d| d.name == name).expect("Apollo-route in het rapport");
        assert_eq!(d.support, Support::Approximated);
        assert!(d.note.contains("MidiVelocity"), "{}", d.note);
        // De Velocity op het Apollo-spoor wordt niet als los lichtdevice gemeld.
        assert!(!p.report.devices.iter().any(|d| d.name == "MidiVelocity" && d.support == Support::Unsupported));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_notes_drum_pad_passes_through_to_the_inner_rack() {
        let base = mini_set("Samples/a.wav", "Lights/x.mid");
        let start = base.find("<DrumBranch>").unwrap();
        let end = base.find("</DrumBranch>").unwrap() + "</DrumBranch>".len();
        let wrapped = drum_branch(128, 0, &format!("<DrumGroupDevice><Branches>{}</Branches></DrumGroupDevice>", &base[start..end]));
        let set = format!("{}{wrapped}{}", &base[..start], &base[end..]);
        let dir = std::env::temp_dir().join(format!("padplay-all-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let c = convert(&doc, &Resolver::new(&dir), &Limits::default(), "All.als").unwrap();
        assert_eq!(c.project.samples.len(), 1);
        assert!(c.project.report.issues.iter().any(|i| i.text.contains("All Notes")));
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

    /// Zoals Squid Game: een Tempo Changer in de keten van een pad zet bij vrij spelen het tempo.
    /// De 2020-versie bewaart tempo, overgang en vertraging in de blob, v1.0 het tempo als
    /// parameter. Een Tempo Changer op een eigen spoor (zoals in Save Yourself) niet.
    #[test]
    fn a_tempo_changer_in_a_pad_chain_sets_the_tempo_on_a_press() {
        let s = sample_set();
        let v2020 = mx("Tempo Changer", "", r#"{"live.dial":[172.0],"live.dial[1]":[11950.45],"live.dial[2]":[0.0037]}"#);
        let v1 = mx("Tempo Changer", r#"<MxDFloatParameter><Name Value="Multi Sample Cycle Length"/><Timeable><Manual Value="155"/></Timeable></MxDFloatParameter>"#, "");
        let at = s.rfind("</Branches></DrumGroupDevice>").unwrap();
        let xml = format!("{}{}{}{}", &s[..at], drum_branch(40, 0, &v2020), drum_branch(41, 0, &format!("{v1}{}", simpler("Samples/a.wav", 99))), &s[at..]);
        // Ook één op een eigen MIDI-spoor: die verandert bij vrij spelen niets.
        let at = xml.find("</Tracks>").unwrap();
        let xml = format!(
            r#"{}<MidiTrack><Name><EffectiveName Value="Tempo Adjust"/></Name><DeviceChain><DeviceChain><Devices>{v1}</Devices></DeviceChain></DeviceChain></MidiTrack>{}"#,
            &xml[..at],
            &xml[at..]
        );
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        // Eigen map met het sample: niet afhankelijk van wat andere tests in de tijdelijke map zetten.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Samples")).unwrap();
        std::fs::write(dir.path().join("Samples/a.wav"), b"RIFF").unwrap();
        let p = convert(&doc, &Resolver::new(dir.path()), &Limits::default(), "Song.als").unwrap().project;
        assert_eq!(p.binding(1, 40).map(|b| b.press.clone()), Some(vec![Action::SetTempo { bpm: 172.0, ramp_ms: 11950.45, delay_ms: 0.0037 }]));
        let press = &p.binding(1, 41).unwrap().press;
        assert!(press.contains(&Action::SetTempo { bpm: 155.0, ramp_ms: 0.0, delay_ms: 0.0 }) && press.iter().any(|a| matches!(a, Action::PlaySample { .. })), "{press:?}");
        let dev = |name: &str| p.report.devices.iter().find(|d| d.name == name).map(|d| (d.support, d.count));
        assert_eq!(dev("Tempo Changer (vrij spelen)"), Some((Support::Approximated, 2)), "{:?}", p.report.devices);
        assert_eq!(dev("Tempo Changer"), Some((Support::Unsupported, 1)));
        assert!(p.validate().is_ok());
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
        let multi_light =
            mx("Multi Light v3.0", r#"<MxDIntParameter><Name Value="Multi Sample Cycle Length"/><Timeable><Manual Value="3"/></Timeable></MxDIntParameter>"#, r#"{"Release Trigger":[0]}"#).replace(
                "<ParameterList>",
                r#"<MxDFullFileDrop><Name Value="dropfile3"/><FileRef><RelativePath Value="Lights/b.mid"/></FileRef></MxDFullFileDrop>
               <MxDFullFileDrop><Name Value="dropfile1"/><FileRef><RelativePath Value="Lights/a.mid"/></FileRef></MxDFullFileDrop><ParameterList>"#,
            );
        let p = conv(&mini_set("Samples/a.wav", "Lights/a.mid").replace(&launcher("Lights/a.mid"), &multi_light));
        let [Action::PlaySample { .. }, Action::Cycle { variants }] = p.binding(0, 36).unwrap().press.as_slice() else { panic!("Multi Light-cyclus ontbreekt") };
        assert_eq!(variants, &[vec![Action::StartLight { clip: 0 }], vec![], vec![Action::StartLight { clip: 1 }]]);
        assert!(p.report.devices.iter().any(|d| d.name == "Multi Light v3.0" && d.support == Support::Approximated));
        // Zoals in Squid Game: Multi Effect in de MIDI-stand (geen blob) met lengte 2 vóór een
        // MIDI Effect Rack met toetszones 36 en 37: per druk de volgende zone.
        let zone_chain = |key: u8, file: &str| {
            format!(
                r#"<MidiEffectBranch><BranchSelectorRange><Min Value="0"/><Max Value="0"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="{key}"/><Max Value="{key}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices>{}</Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#,
                launcher(file)
            )
        };
        let length = r#"<MxDIntParameter><Name Value="Multi Sample Cycle Length"/><Timeable><Manual Value="2"/></Timeable></MxDIntParameter>"#;
        let midi_effect = mx("Multi Effect", length, "");
        let lights = format!(
            r#"{midi_effect}<MidiEffectGroupDevice><ChainSelector><Manual Value="0"/></ChainSelector><Branches>{}{}</Branches></MidiEffectGroupDevice>"#,
            zone_chain(37, "Lights/b.mid"),
            zone_chain(36, "Lights/a.mid")
        );
        let p = conv(&mini_set("Samples/a.wav", "Lights/a.mid").replace(&launcher("Lights/a.mid"), &lights));
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let [Action::PlaySample { .. }, Action::Cycle { variants }] = p.binding(0, 36).unwrap().press.as_slice() else { panic!("{:?}", p.binding(0, 36).unwrap().press) };
        assert_eq!(variants.iter().map(light).collect::<Vec<_>>(), ["a", "b"]);
        assert!(p.report.devices.iter().any(|d| d.name == "Multi Effect (MIDI)" && d.support == Support::Approximated), "{:?}", p.report.devices);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zoals Bangarang: een macro van de Drum Rack (geautomatiseerd) stuurt via de macro van het
    /// Instrument Rack in elke pad de ketenkiezer. Elke waarde is een pagina; de lijn wordt een
    /// paginawissel en staat niet meer bij de niet afgespeelde automatisering.
    #[test]
    fn drum_rack_macro_that_picks_chains_in_the_pads_becomes_pages() {
        let dir = std::env::temp_dir().join(format!("padplay-drummacro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Samples/a.wav", b"RIFF");
        write(&dir, "Samples/b.wav", b"RIFF");
        let chain = |sel: u8, file: &str| {
            format!(
                r#"<InstrumentBranch><BranchSelectorRange><Min Value="{sel}"/><Max Value="{sel}"/></BranchSelectorRange><ZoneSettings><KeyRange><Min Value="0"/><Max Value="127"/></KeyRange></ZoneSettings><DeviceChain><MidiToAudioDeviceChain><Devices>{}</Devices></MidiToAudioDeviceChain></DeviceChain></InstrumentBranch>"#,
                simpler(file, 99)
            )
        };
        let to_macro = r#"<KeyMidi><Channel Value="16"/><NoteOrController Value="0"/><IsNote Value="false"/></KeyMidi>"#;
        let pad_rack = format!(
            r#"<InstrumentGroupDevice><ChainSelector><Manual Value="0"/><AutomationTarget Id="70"/>{to_macro}</ChainSelector><MacroControls.0><Manual Value="0"/><AutomationTarget Id="71"/>{to_macro}</MacroControls.0><Branches>{}{}</Branches></InstrumentGroupDevice>"#,
            chain(0, "Samples/a.wav"),
            chain(1, "Samples/b.wav")
        );
        let drum =
            format!(r#"<DrumGroupDevice><MacroControls.0><Manual Value="0"/><AutomationTarget Id="80"/></MacroControls.0><Branches>{}</Branches></DrumGroupDevice>"#, drum_branch(36, 0, &pad_rack));
        let env = r#"<AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value="80"/></EnvelopeTarget><Automation><Events><FloatEvent Time="-63072000" Value="0"/><FloatEvent Time="8" Value="0"/><FloatEvent Time="8" Value="1"/></Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes>"#;
        let base = mini_set("Samples/a.wav", "Lights/none.mid");
        let start = base.find(r#"<MidiTrack><Name><EffectiveName Value="Audio Channel"/></Name>"#).unwrap();
        let end = start + base[start..].find("</MidiTrack>").unwrap() + "</MidiTrack>".len();
        let track = format!(r#"<MidiTrack><Name><EffectiveName Value="Samples"/></Name>{env}<DeviceChain><DeviceChain><Devices>{drum}</Devices></DeviceChain></DeviceChain></MidiTrack>"#);
        let set = format!("{}{track}{}", &base[..start], &base[end..]);
        let doc = Doc::parse(set.as_bytes(), &Limits::default()).unwrap();
        let p = convert(&doc, &Resolver::new(&dir), &Limits::default(), "DrumMacro.als").unwrap().project;
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        assert_eq!(p.pages.len(), 2);
        let file = |page: usize| match p.binding(page, 36).map(|b| b.press.as_slice()) {
            Some([Action::PlaySample { sample }, ..]) => p.samples[*sample].file.clone(),
            other => panic!("pagina {page}: {other:?}"),
        };
        assert_eq!((file(0), file(1)), ("assets/Samples/a.wav".to_string(), "assets/Samples/b.wav".to_string()));
        assert!(p.report.devices.iter().any(|d| d.name == "Drum Rack (macro = pagina)"), "{:?}", p.report.devices);
        assert!(!p.report.issues.iter().any(|i| i.text.contains("Niet afgespeelde automatisering")), "{:?}", p.report.issues);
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

    #[test]
    fn legacy_live_macro_uses_inline_envelope_and_note_range_for_pages() {
        let xml = r#"<MidiTrack><InstrumentGroupDevice>
            <ChainSelector><KeyMidi><Channel Value="16"/><NoteOrController Value="0"/></KeyMidi>
            <AutomationTarget Id="20"/><ArrangerAutomation><Events><FloatEvent Time="-63072000" Value="0"/></Events></ArrangerAutomation></ChainSelector>
            <MacroControls.0><KeyMidi><IsNote Value="true"/><LowerRangeNote Value="100"/><UpperRangeNote Value="101"/></KeyMidi>
            <MidiControllerRange><Min Value="0"/><Max Value="1"/></MidiControllerRange>
            <AutomationTarget Id="10"/><ArrangerAutomation><Events>
            <FloatEvent Time="-63072000" Value="0"/><FloatEvent Time="4" Value="0"/><FloatEvent Time="4" Value="1"/>
            </Events></ArrangerAutomation></MacroControls.0>
            <Branches><InstrumentBranch><BranchSelectorRange><Min Value="0"/><Max Value="0"/></BranchSelectorRange></InstrumentBranch>
            <InstrumentBranch><BranchSelectorRange><Min Value="1"/><Max Value="1"/></BranchSelectorRange></InstrumentBranch></Branches>
            </InstrumentGroupDevice></MidiTrack>"#;
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let rack = doc.root().child("InstrumentGroupDevice").unwrap();
        let automation = chain_automation(doc.root(), rack).unwrap();
        assert_eq!(automation.id, "10");
        assert_eq!(page_changes(automation.initial, &automation.points, 2), (0, vec![PageChange { beat: 4.0, page: 1 }]));
        assert_eq!(legacy_page_buttons(rack, 2).unwrap(), [PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }]);
    }

    #[test]
    fn tutorial_page_buttons_give_page_changes_for_autoplay() {
        let n = |beat: f64, note: u8| TimelineNote { beat, len: 0.25, note, velocity: 127 };
        let buttons = [PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }, PageButton { note: 102, page: 2 }];
        // Vize: pagina 1 aan het begin (geen wissel), dan 2, nog eens 2 (telt niet), 3 en terug naar 1.
        let tut = [n(4.0, 100), n(10.0, 45), n(34.5, 101), n(40.0, 101), n(84.0, 102), n(180.0, 100)];
        let (start, changes) = tutorial_page_changes(&tut, &buttons, 4.0);
        assert_eq!(start, 0);
        assert_eq!(changes, vec![PageChange { beat: 30.5, page: 1 }, PageChange { beat: 80.0, page: 2 }, PageChange { beat: 176.0, page: 0 }]);
        assert!(tutorial_page_changes(&[n(1.0, 45)], &buttons, 0.0).1.is_empty());
    }

    fn pitch_branch(lo: u8, hi: u8, pitch: i32) -> String {
        format!(
            r#"<MidiEffectBranch><ZoneSettings><KeyRange><Min Value="{lo}"/><Max Value="{hi}"/></KeyRange></ZoneSettings><DeviceChain><MidiToMidiDeviceChain><Devices><MidiPitcher><Pitch><Manual Value="{pitch}"/></Pitch></MidiPitcher></Devices></MidiToMidiDeviceChain></DeviceChain></MidiEffectBranch>"#
        )
    }

    #[test]
    fn static_light_chain_routes_signed_pitch_scale_and_chord_around_iris() {
        let iris = mx("Iris", "", r#"{"table":[0,3,13,0],"Rate":[7],"live.text":[1],"live.text[1]":[0]}"#);
        let rack = format!("<MidiEffectGroupDevice><Branches>{}{}</Branches></MidiEffectGroupDevice>", pitch_branch(36, 36, 4), pitch_branch(37, 37, 0));
        let mapping: String = (0..12).map(|i| format!(r#"<Mapping.{i}><Manual Value="{}"/></Mapping.{i}>"#, if i == 4 { 2 } else { i })).collect();
        let pitch = r#"<MidiPitcher><Lowest><Manual Value="38"/></Lowest><Range><Manual Value="0"/></Range><Pitch><Manual Value="-1"/></Pitch></MidiPitcher>"#;
        let chord = r#"<MidiChord><Shift1><Manual Value="2"/></Shift1><Shift2><Manual Value="2"/></Shift2></MidiChord>"#;
        let mut set = mini_set("Samples/a.wav", "Lights/x.mid").replace("<KeyRange><Min Value=\"36\"/><Max Value=\"36\"/></KeyRange>", "<KeyRange><Min Value=\"36\"/><Max Value=\"37\"/></KeyRange>");
        let start = set.find("<MxDeviceMidiEffect>").unwrap();
        let end = set.find("</MxDeviceMidiEffect>").unwrap() + "</MxDeviceMidiEffect>".len();
        set.replace_range(start..end, &format!("{rack}<MidiScale>{mapping}</MidiScale>{iris}{pitch}{chord}"));
        let limits = Limits::default();
        let doc = Doc::parse(set.as_bytes(), &limits).unwrap();
        let project = convert(&doc, &Resolver::new(Path::new(".")), &limits, "Routed.als").unwrap().project;
        let notes: Vec<_> = project
            .binding(0, 36)
            .unwrap()
            .press
            .iter()
            .filter_map(|a| {
                let Action::StartLight { clip } = *a else { return None };
                let clip = &project.lights[clip];
                assert_eq!(clip.repeat_ticks, Some(960));
                Some(clip.events[0].note)
            })
            .collect();
        assert_eq!(notes, [37, 39]);
        assert!(project.binding(0, 37).is_none_or(|b| !b.press.iter().any(|a| matches!(a, Action::StartLight { .. }))));
        assert!(project.report.devices.iter().any(|d| d.name == "MidiChord (statisch)" && d.support == Support::Approximated));
    }

    #[test]
    fn chord_velocity_factors_and_scale_fold() {
        let read = |xml: &str| {
            let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
            NoteTransform::read(doc.root(), &HashSet::new()).unwrap()
        };
        let held = |pitch| Timed { velocity: 100, ..Timed::held(pitch) };
        // Chord: +4 op 50 %, +7 op 200 % (begrensd op 127); de oorspronkelijke noot blijft gelijk.
        let chord = read(
            r#"<MidiChord><Shift1><Manual Value="4"/></Shift1><Velocity1><Manual Value="0.5"/></Velocity1><Shift2><Manual Value="7"/></Shift2><Velocity2><Manual Value="2"/></Velocity2></MidiChord>"#,
        );
        let out: Vec<(u8, u8)> = chord.apply(held(40)).iter().map(|n| (n.pitch, n.velocity)).collect();
        assert_eq!(out, [(40, 100), (44, 50), (47, 127)]);
        // Scale met Fold: C → A (+9) wordt een octaaf lager (−3), zoals in de handleiding.
        let mapping: String = (0..12).map(|i| format!(r#"<Mapping.{i}><Manual Value="{}"/></Mapping.{i}>"#, if i == 0 { 9 } else { i })).collect();
        let folded = read(&format!(r#"<MidiScale>{mapping}<Fold><Manual Value="true"/></Fold></MidiScale>"#));
        assert_eq!(folded.apply(held(60)).iter().map(|n| n.pitch).collect::<Vec<_>>(), [57]);
        let plain = read(&format!(r#"<MidiScale>{mapping}<Fold><Manual Value="false"/></Fold></MidiScale>"#));
        assert_eq!(plain.apply(held(60)).iter().map(|n| n.pitch).collect::<Vec<_>>(), [69]);
        // Een toonladder uit de clip (Use Current Scale) wordt niet geraden.
        let doc = Doc::parse(format!(r#"<MidiScale>{mapping}<UseCurrentScale><Manual Value="true"/></UseCurrentScale></MidiScale>"#).as_bytes(), &Limits::default()).unwrap();
        assert!(NoteTransform::read(doc.root(), &HashSet::new()).is_none());
    }

    #[test]
    fn resonator_starts_follow_the_note_times_and_pads_label() {
        let at = |pitch, s: f64| Timed { pitch, velocity: 127, start: Moment::Press(s), end: Moment::Press(s + 0.1), shaped: true };
        let late = Timed { start: Moment::Release(0.0), ..at(40, 0.0) };
        assert_eq!(resonator_starts(&[at(36, 0.0), at(40, 0.5), at(40, 0.5), at(40, 1.0), late]), [(36, Some(0.0)), (40, Some(0.5)), (40, Some(1.0)), (40, None)]);
        assert_eq!(pads_label(0, 127), " → alle knoppen");
        assert_eq!(pads_label(40, 43), " → 4 knop(pen), noot 40–43");
        assert_eq!(pads_label(124, 127), " → geen knop op de Launchpad (noot 124–127)");
        assert_eq!(pads_label(50, 40), " → geen knop (toetszones sluiten elkaar uit)");
    }

    /// Handmatig: waar staan MIDI-effecten (PADPLAY_DUMP_TAG, standaard MidiNoteLength) in
    /// uitgepakte Live Sets (map in PADPLAY_DUMP_DIR)? Telt per keten-handtekening.
    #[test]
    #[ignore]
    fn dump_midi_effect_positions() {
        let Ok(dir) = std::env::var("PADPLAY_DUMP_DIR") else { return };
        let tag = std::env::var("PADPLAY_DUMP_TAG").unwrap_or_else(|_| "MidiNoteLength".into());
        fn walk(n: Node<'_>, path: &mut Vec<String>, tag: &str, out: &mut std::collections::BTreeMap<String, usize>) {
            if n.tag() == "Devices" {
                let list: Vec<Node<'_>> = n.children().collect();
                for (i, d) in list.iter().enumerate() {
                    if d.tag() == tag {
                        let after: Vec<String> = list[i + 1..].iter().map(|x| device_name(*x)).collect();
                        let before: Vec<String> = list[..i].iter().map(|x| device_name(*x)).collect();
                        let p = |k: &str| d.val(&format!("{k}/Manual")).unwrap_or("-").to_string();
                        let automated = d.subtree().any(|x| x.tag() == "KeyMidi") || d.subtree().any(|x| x.tag() == "AutomationTarget" && x.attr("Id").is_some_and(|id| id != "0"));
                        let key = format!(
                            "{} {} | voor: [{}] | na: [{}] | on={} mode={} sync={} len={} synced={} gate={} map/auto={}",
                            d.document_index(),
                            path.join(" > "),
                            before.join(", "),
                            after.join(", "),
                            p("On"),
                            p("Mode"),
                            p("SyncState"),
                            p("Length"),
                            p("SyncedLength"),
                            p("Gate"),
                            automated
                        );
                        *out.entry(key).or_insert(0) += 1;
                    }
                }
            }
            let label = match n.tag() {
                "MidiTrack" | "AudioTrack" | "GroupTrack" | "ReturnTrack" => Some(format!("{}:{}", n.tag(), n.val("Name/EffectiveName").unwrap_or("?"))),
                "DrumGroupDevice" | "InstrumentGroupDevice" | "MidiEffectGroupDevice" | "AudioEffectGroupDevice" => Some(n.tag().replace("GroupDevice", "")),
                "MxDeviceMidiEffect" | "MxDeviceInstrument" | "MxDeviceAudioEffect" => Some(device_name(n)),
                _ => None,
            };
            if let Some(l) = &label {
                path.push(l.clone());
            }
            for c in n.children() {
                walk(c, path, tag, out);
            }
            if label.is_some() {
                path.pop();
            }
        }
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(f.path()) else { continue };
            let Ok(doc) = Doc::parse(&bytes, &Limits::default()) else { continue };
            let mut out = std::collections::BTreeMap::new();
            walk(doc.root(), &mut Vec::new(), &tag, &mut out);
            for (k, n) in out {
                println!("{} {n}× {k}", f.file_name().to_string_lossy());
            }
        }
    }
}
