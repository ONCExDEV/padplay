//! Adapters voor Max for Live-devices die in Launchpad-projecten voorkomen.
//!
//! PadPlay voert nooit Max-patches uit. Het gedrag hieronder is afgeleid uit de opgeslagen
//! instellingen in de Live Set en uit wat de devices aantoonbaar doen; elk device krijgt een
//! eerlijke status (nagebootst, benaderd, niet nodig, niet ondersteund of onbekend).

use super::executor::PaletteSequence;
use super::layout::{note_to_pad, pad_to_note};
use super::model::{ControlEvent, Delay, Depth, ProjectControl, Support};
use super::xml::Node;
use crate::device::Pad;
use serde_json::Value;

/// Wat PadPlay met een device doet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Paginaknoppen (rechterkolom) wisselen van pagina.
    PageSwitcher,
    /// Na een druk (met vertraging) naar een vaste pagina.
    AutoPage,
    /// Outbreak Twist met opgeslagen macrodoelen.
    Twist,
    /// Speelt een lichtbestand af bij een druk.
    MidiLauncher,
    /// MIDIFire leest een vast MIDI-lichtbestand uit zijn hoofdslot.
    MidiFire,
    /// Mat1jaczyyy's Lightweight: MIDI-bestand en optionele gedeelde choke-groep.
    Lightweight,
    /// Lagen van lichteffecten (benaderd: laatste kleur wint).
    Depths,
    /// Gegenereerde rimpel-/golfeffecten; bekende instellingen van v1.0, v2.0, v3.0 en v3.0.1
    /// worden benaderd (zie `resonator`).
    Resonator,
    /// Iris: gegenereerde kleureffecten uit kleurtabellen; niet nagebootst.
    Iris,
    /// Kiest welke pads naar de Resonator gaan; hoort daarbij.
    GridFilter,
    /// Zet toonhoogte/aanslag van tutorialnoten (de gidskleur).
    SetNotes,
    /// Invoer/uitvoer/apparaatinstellingen: PadPlay regelt de Launchpad zelf.
    Routing,
    /// Projectbediening, waaronder projectbrede licht- en tellerresets.
    ProjectControl,
    /// Oefenschakelaar in het project; alleen bekend in de uit-stand (dan doet hij niets).
    PracticeMode,
    /// Eigen kleurtabel voor video; niet gebruikt.
    VideoPalette,
    /// Meerdere lichtbestanden op één pad (`dropfile1`, `dropfile2` …), per druk het volgende.
    MultiMidi,
    /// Multi Light v3.0 heeft 32 vaste slots en een eigen cycluslengte.
    MultiLight3,
    /// Vóór een Instrument Rack: per druk de volgende keten (round-robin over samples).
    MultiEffect,
    /// Kaskobi's Top Lights: lichtnoten buiten 36–123 worden CC's (+63, dus 28–35 → CC 91–98 = de
    /// bovenste rij); 36–123 gaan ongewijzigd door. PadPlay zet 28–35 zelf op de bovenste rij.
    TopLights,
    /// Mat1jaczyyy's Multi: een teller per device die bij elke noot-aan verder telt (0..Count−1).
    /// In de stand Note telt hij de waarde op bij de toonhoogte; in de stand Macro zet hij Macro 1
    /// van het volgende device.
    Multi,
    /// Mat1jaczyyy's Multi Reset: een noot-aan (of CC 121) zet alle Multi-tellers terug.
    MultiReset,
    /// Verbindt het spoor met Apollo Studio: de lichten komen uit een Apollo-project ernaast.
    ApolloConnector,
    Unknown,
}

pub struct Adapter {
    pub kind: Kind,
    pub support: Support,
    pub note: &'static str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct LightFileSettings {
    pub skip_silence: bool,
    pub choke_group: Option<u8>,
}

/// Herken een Max-device aan de bestandsnaam van de patch (zonder versie-eisen).
pub fn identify(patch: &str) -> Adapter {
    // Gedownloade devices heten vaak met plustekens ("Page+Switcher", "Wormhole+Lite").
    let p = patch.to_ascii_lowercase().replace('+', " ");
    let has = |s: &str| p.contains(s);
    // Ableton nummert kopieën met dezelfde naam als "Multi-1", "Multi-2" …
    let base = match p.rsplit_once('-') {
        Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit()) => head.trim(),
        _ => p.trim(),
    };
    let (kind, support, note) = if base == "multi" {
        (Kind::Multi, Support::Unsupported, "Macro-stand of onbekende instellingen; alleen de Note-stand vóór klanken wordt nagebootst")
    } else if base == "multi reset" {
        (Kind::MultiReset, Support::Native, "een druk zet alle Multi-tellers terug naar het begin")
    } else if has("apollo connector") {
        (Kind::ApolloConnector, Support::Unsupported, "lichten komen uit Apollo Studio; geen .approj-bestand naast de Set gevonden")
    } else if has("page switcher") {
        (Kind::PageSwitcher, Support::Native, "paginaknoppen 1–8 in de rechterkolom")
    } else if has("auto-page") || has("auto page") {
        (Kind::AutoPage, Support::Native, "automatisch naar een pagina na een druk, met vertraging")
    } else if has("wormhole") {
        // Zelfde opgeslagen instellingen als Auto-Page (pagina, notenwaarde, ms, sync); in xenogenesis
        // valt elke paginawissel in het arrangement 1/16 na een druk op de pad met dit device.
        (Kind::AutoPage, Support::Native, "na een druk naar een vaste pagina (zelfde instellingen als Auto-Page)")
    } else if p == "twist" || p.starts_with("twist-") {
        (Kind::Twist, Support::Unsupported, "vereist een directe paginaopdracht naar een herkende paginamacro")
    } else if has("multimidi") || has("multi midi") {
        // Afgeleid uit Carol of the BASS: pads met twee lichtbestanden worden twee keer gedrukt en
        // het eerste bestand eindigt waar het tweede begint.
        (Kind::MultiMidi, Support::Approximated, "wisselt per druk naar het volgende lichtbestand (volgorde afgeleid uit het project)")
    } else if p == "multi light v3.0" || p.starts_with("multi light v3.0-") {
        (Kind::MultiLight3, Support::Unsupported, "vereist een vaste cycluslengte, indrukken als trigger en een route met één inkomende noot")
    } else if has("multi effect") || has("multi-effect") {
        // Afgeleid uit Carol of the BASS: de tweede keten speelt het stuk audio dat precies het
        // drukinterval later in hetzelfde bestand ligt.
        (Kind::MultiEffect, Support::Approximated, "wisselt per druk naar de volgende keten van het Instrument Rack (afgeleid uit het project)")
    } else if has("midi launcher") {
        (Kind::MidiLauncher, Support::Native, "speelt het originele lichtbestand af in tellen; in Automatisch volgt het de tempowissels van het arrangement")
    } else if has("midiext") {
        // Zelfde rol als MIDI Launcher: per pad een .mid-lichtbestand (MxDFullFileDrop) in hetzelfde
        // formaat (96 ticks per tel, aanslag = paletkleur); gezien in Senorita (Robbie Mendez Remix).
        (Kind::MidiLauncher, Support::Native, "speelt het originele lichtbestand af in tellen; in Automatisch volgt het de tempowissels van het arrangement")
    } else if has("midifire") {
        (Kind::MidiFire, Support::Unsupported, "deze versie of instellingen van MIDIFire worden nog niet gelezen")
    } else if p == "lightweight" || p.starts_with("lightweight-") {
        (Kind::Lightweight, Support::Unsupported, "onbekend MIDI-slot of onbekende choke-instelling")
    } else if has("depths") {
        // Gedrag afgeleid uit de opbouw van de patch (niet gemeten in Ableton): Selector stuurt de
        // noten naar een laag van een kanaal, Mixer toont per noot de bovenste laag die aan staat.
        (Kind::Depths, Support::Approximated, "lichtlagen: per kanaal en noot de bovenste laag die aan staat (afgeleid uit de patch)")
    } else if has("resonator") {
        (Kind::Resonator, Support::Unsupported, "gegenereerde rimpeleffecten worden niet nagebootst")
    } else if p.trim() == "iris" || p.starts_with("iris ") || p.starts_with("iris-") {
        (Kind::Iris, Support::Unsupported, "gegenereerde kleureffecten (kleurtabellen) worden niet nagebootst")
    } else if has("grid filter") {
        (Kind::GridFilter, Support::Unsupported, "hoort bij de Resonator")
    } else if has("set notes") {
        (Kind::SetNotes, Support::Native, "kleur van de tutorialaanwijzingen")
    } else if has("midi manager") || has("input manager") || has("output manager") {
        (Kind::Routing, Support::NotNeeded, "PadPlay verbindt en vertaalt de Launchpad zelf")
    } else if has("midi+led+setup") || has("midi led setup") {
        // Uit de patch (statisch gelezen): SysEx naar de Launchpad (stand kiezen), kanaal- en
        // CC-beheer en kleurtabellen voor oudere modellen (RG van de Launchpad S, enz.).
        (
            Kind::Routing,
            Support::Approximated,
            "zet de gekozen Launchpad in de juiste stand en vertaalt kleuren voor oudere modellen; PadPlay stuurt de Mini MK3 zelf aan en geeft het palet ongewijzigd door (Color Imitation Mode niet nagebootst)",
        )
    } else if has("eyedrop") {
        // Uit de patch (statisch gelezen): Live API op de geselecteerde clip (`get_selected_notes`,
        // `replace_selected_notes`): kleuren in lichtclips omzetten tijdens het maken.
        (Kind::Routing, Support::NotNeeded, "hulpmiddel om kleuren in lichtclips te bewerken tijdens het maken; speelt zelf geen licht of klank")
    } else if has("project control") {
        (Kind::ProjectControl, Support::Unsupported, "Ableton-bediening (transport, opnemen, maskers) wordt niet uitgevoerd")
    } else if has("practice mode") {
        (Kind::PracticeMode, Support::Unknown, "oefenschakelaar; wat hij aan doet is onbekend")
    } else if p.replace([' ', '_', '-'], "").starts_with("toplights") {
        // Uit de opbouw van de patch (statisch gelezen, Pro-stand): `split 36 123` laat die noten
        // ongewijzigd door; de rest gaat via `+ 63` naar ctlout, dus 28–35 → CC 91–98.
        (Kind::TopLights, Support::Native, "lichtnoten 28–35 op de bovenste rij (de patch zet ze om naar CC 91–98), andere noten ongewijzigd door")
    } else if has("video palette") {
        (Kind::VideoPalette, Support::NotNeeded, "kleurtabel voor video-opnames; de Launchpad gebruikt zijn eigen palet")
    } else {
        (Kind::Unknown, Support::Unknown, "onbekend Max for Live-device")
    };
    Adapter { kind, support, note }
}

/// Zoals [`identify`], maar met de opgeslagen toestand erbij: een device dat in het project uit
/// staat of niets doet, telt niet als onbekend.
pub fn adapter(device: Node<'_>, patch: &str) -> Adapter {
    let mut a = identify(patch);
    if a.kind == Kind::PracticeMode && blob_num(&blob(device), "Practice").is_some_and(|v| v < 0.5) {
        a.support = Support::NotNeeded;
        a.note = "staat uit in het project en doet dan niets";
    }
    let b = blob(device);
    if a.kind == Kind::MidiFire && midi_fire_file(device, patch).is_some() {
        a.support = Support::Approximated;
        a.note = "origineel MIDI-lichtbestand bij pad-aanslag; aparte timing, stopgedrag en remix nog niet volledig nagebootst";
    }
    if a.kind == Kind::Lightweight && lightweight_file(device).is_some() {
        a.support = Support::Approximated;
        a.note = "originele MIDI-lichtclip en gedeelde choke-groep; aanslagfilters en timing nog niet vergeleken met Ableton";
    }
    let releases = blob_num(&b, "Release Trigger").is_some_and(|v| v >= 0.5);
    if (a.kind == Kind::MultiMidi && releases) || (a.kind == Kind::MultiEffect && !multi_effect_cycles(device) && multi_effect_midi_count(device).is_none()) {
        a.support = Support::Unknown;
        a.note = "afwijkende instellingen (loslaten of geen multi-sample-modus); gedrag onbekend";
    }
    a
}

/// Multi in de Note-stand: het aantal stappen (Count). Uit de patch (statisch gelezen): een
/// noot-aan zet eerst de toonhoogte klaar, dan telt `counter` (0..Count−1, begint bij 0) en `+`
/// telt die waarde op bij de toonhoogte; noot-uit gaat via `midiflush` naar de gespeelde noten.
/// `None` in de Macro-stand (`live.text` = 1) of bij onbekende waarden.
pub(super) fn multi_note_count(device: Node<'_>) -> Option<u8> {
    let b = blob(device);
    if blob_num(&b, "live.text") != Some(0.0) {
        return None;
    }
    let count = blob_num(&b, "live.numbox")?;
    (count.fract() == 0.0 && (1.0..=64.0).contains(&count)).then_some(count as u8)
}

pub(super) fn midi_fire_file<'a>(device: Node<'a>, patch: &str) -> Option<Node<'a>> {
    if !patch.eq_ignore_ascii_case("LaunchpadLights_MIDIFire_1.0b")
        || param(device, "remix_active") != Some(0.0)
        || ["colors_in_value", "colors_out_value"].iter().any(|name| param(device, name) != Some(1.0))
    {
        return None;
    }
    single_light_slot(device)
}

fn lightweight_file(device: Node<'_>) -> Option<(Node<'_>, LightFileSettings)> {
    let b = blob(device);
    let choke = blob_num(&b, "umenu")?;
    if choke.fract() != 0.0 || !(0.0..=5.0).contains(&choke) {
        return None;
    }
    let settings = LightFileSettings { choke_group: (choke != 0.0).then_some(choke as u8), ..LightFileSettings::default() };
    Some((single_light_slot(device)?, settings))
}

fn single_light_slot(device: Node<'_>) -> Option<Node<'_>> {
    let mut files = device.descendants("MxDFullFileDrop");
    let file = files.next()?;
    (file.val("Name") == Some("live.drop[23]") && files.next().is_none()).then_some(file)
}

/// De verschillende bestandsdevices leveren dezelfde clipinstellingen aan de speler.
pub(super) fn midi_light_file<'a>(device: Node<'a>, name: &str, kind: Kind) -> Option<(Node<'a>, LightFileSettings)> {
    match kind {
        Kind::MidiLauncher => Some((device.find("MxDFullFileDrop")?, LightFileSettings { skip_silence: skips_silence(device, name), ..LightFileSettings::default() })),
        Kind::MidiFire => Some((midi_fire_file(device, name)?, LightFileSettings::default())),
        Kind::Lightweight => lightweight_file(device),
        _ => None,
    }
}

pub(super) const GRID_FILTER_MODE: &str = "Multi Sample Mode[3]";

/// Lees de uitgaande notenmasker van een vaste stand. Toggle wijzigt in Max de matrix,
/// maar de uitgang van die tak is niet aangesloten op MIDI-uitvoer.
pub(super) fn grid_filter(device: Node<'_>) -> Option<(u128, bool)> {
    let b = blob(device);
    match param(device, GRID_FILTER_MODE).or_else(|| blob_num(&b, GRID_FILTER_MODE))? {
        0.0 => {}
        1.0 => return Some((0, true)),
        _ => return None,
    }
    // De matrix gebruikt kolommen van links en rijen van boven, allebei vanaf 0.
    let cells = b.get("matrixctrl")?.as_array()?;
    let (triples, remainder) = cells.as_chunks::<3>();
    if !remainder.is_empty() {
        return None;
    }
    let coordinate = |value: &Value| {
        let n = value.as_f64()?;
        ((0.0..=9.0).contains(&n) && n.fract() == 0.0).then_some(n as u8)
    };
    let mut keys = 0;
    for cell in triples {
        let x = coordinate(&cell[0])?;
        let y = coordinate(&cell[1])?;
        let note = match (x, y) {
            (9, 0) => Some(27),
            (0, 9) => Some(126),
            (9, 9) => Some(127),
            _ => pad_to_note(Pad::new(x, 9 - y)),
        }?;
        match cell[2].as_f64()? {
            1.0 => keys |= 1u128 << note,
            0.0 => keys &= !(1u128 << note),
            _ => return None,
        }
    }
    Some((keys, false))
}

/// Iris gebruikt een nul als afsluiting van de actieve tabel.
pub(super) fn iris(device: Node<'_>) -> Option<PaletteSequence> {
    let b = blob(device);
    let table = b.get("table")?.as_array()?;
    if table.len() > 128 || table.first()?.as_u64() != Some(0) {
        return None;
    }
    let mut colors = Vec::new();
    let mut ended = false;
    for cell in &table[1..] {
        match cell.as_u64()? {
            0 => ended = true,
            n @ 1..=127 if !ended => colors.push(n as u8),
            _ => return None,
        }
    }
    if colors.is_empty() || b.as_object()?.iter().any(|(key, value)| key.starts_with("table[") && Some(value) != b.get("table")) {
        return None;
    }
    let interval = match blob_num(&b, "live.text[1]")? {
        0.0 => {
            let rate = blob_num(&b, "Rate")?;
            if rate.fract() != 0.0 || !(0.0..=8.0).contains(&rate) {
                return None;
            }
            Delay::Beats(4.0 / [128.0, 64.0, 48.0, 32.0, 24.0, 16.0, 12.0, 8.0, 4.0][rate as usize])
        }
        1.0 => Delay::Ms(blob_num(&b, "Rate[2]").filter(|v| (1.0..=60_000.0).contains(v))?),
        _ => return None,
    };
    let repeat_while_held = match blob_num(&b, "live.text")? {
        0.0 => false,
        1.0 => true,
        _ => return None,
    };
    Some(PaletteSequence { colors, interval, repeat_while_held })
}
/// Depths Selector: kanaal (`live.numbox`, 1..=8) en laag (`live.numbox[1]`, -3..=3).
/// `Ok(None)` bij bypass (`pictctrl` aan: noten gaan gewoon door), `Err` als de instellingen
/// ontbreken of buiten bereik liggen.
pub fn depths_selector(device: Node<'_>) -> Result<Option<Depth>, ()> {
    let b = blob(device);
    if blob_num(&b, "pictctrl").is_some_and(|v| v >= 0.5) {
        return Ok(None);
    }
    let channel = blob_num(&b, "live.numbox").ok_or(())?;
    let layer = blob_num(&b, "live.numbox[1]").ok_or(())?;
    if !(1.0..=8.0).contains(&channel) || !(-3.0..=3.0).contains(&layer) {
        return Err(());
    }
    Ok(Some(Depth { channel: channel.round() as u8, layer: layer.round() as i8 }))
}

/// Depths Mixer: zijn kanaal (`live.numbox`, 1..=8). Noten die hem rechtstreeks bereiken (niet via
/// een Selector) komen in laag 0 van dat kanaal.
pub fn depths_mixer(device: Node<'_>) -> Option<Depth> {
    let channel = blob_num(&blob(device), "live.numbox").filter(|c| (1.0..=8.0).contains(c))?;
    Some(Depth { channel: channel.round() as u8, layer: 0 })
}

/// Multi Effect in de vorm die PadPlay kent: multi-sample-modus aan, niet op loslaten.
pub fn multi_effect_cycles(device: Node<'_>) -> bool {
    let b = blob(device);
    blob_num(&b, "Multi Sample Mode").is_some_and(|v| v >= 0.5) && blob_num(&b, "Release Trigger").unwrap_or(0.0) < 0.5
}

/// Multi Effect in de MIDI-stand (`Multi Sample Mode` 0, ook als de blob ontbreekt: dat is de
/// standaardwaarde in de patch): het aantal stappen (`Multi Sample Cycle Length`). Uit de patch
/// (statisch gelezen): alleen noot-aan telt (`stripnote`), de teller loopt 0..lengte−1 vanaf 0 en
/// wordt opgeteld bij de toonhoogte; aanslag 127, lengte 150 ms; Multi Reset zet de teller op 0.
/// `None` bij loslaten of onbekende waarden.
pub fn multi_effect_midi_count(device: Node<'_>) -> Option<u8> {
    let b = blob(device);
    if blob_num(&b, "Multi Sample Mode").unwrap_or(0.0) != 0.0 || blob_num(&b, "Release Trigger").unwrap_or(0.0) != 0.0 {
        return None;
    }
    let count = param(device, "Multi Sample Cycle Length").or_else(|| blob_num(&b, "Multi Sample Cycle Length"))?;
    (count.fract() == 0.0 && (1.0..=64.0).contains(&count)).then_some(count as u8)
}

/// MultiMIDI: wisselt alleen bij indrukken (niet bij loslaten).
pub fn multi_midi_cycles(device: Node<'_>) -> bool {
    blob_num(&blob(device), "Release Trigger").unwrap_or(0.0) < 0.5
}

/// De opgeslagen toestand van een Max-device (`MxDBlob`, hex-gecodeerde JSON).
pub fn blob(device: Node<'_>) -> Value {
    let Some(b) = device.find("MxDBlob").and_then(|n| n.child("Blob")).and_then(|n| n.text()) else { return Value::Null };
    let hex: Vec<u8> = b.bytes().filter(|c| c.is_ascii_hexdigit()).collect();
    if !hex.len().is_multiple_of(2) || hex.len() > 8_000_000 {
        return Value::Null;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.chunks(2) {
        let s = std::str::from_utf8(pair).unwrap_or("00");
        bytes.push(u8::from_str_radix(s, 16).unwrap_or(0));
    }
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Eerste getal van een blobwaarde (`"live.numbox": [ 2 ]`).
pub fn blob_num(v: &Value, key: &str) -> Option<f64> {
    match v.get(key)? {
        Value::Array(a) => a.first()?.as_f64(),
        x => x.as_f64(),
    }
}

/// Kaskobi's Tempo Changer: wat een druk met het tempo doet, statisch uit de Set (de patch wordt
/// niet uitgevoerd). Beide lokale patches sturen bij elke noot-aan (`midiin` → `midiparse` →
/// `stripnote`) `set tempo` naar `live_set` en geven de MIDI ongewijzigd door (`midiout`):
/// - v1.0 (SHA-256 `C7CBC155…34B1E6`): meteen het tempo uit de parameter
///   "Multi Sample Cycle Length" (20–999, de BPM-knop);
/// - 2020 (SHA-256 `AE7CDB55…5B91C33`): `live.dial` (tempo), `live.dial[1]` (Transition, ms) en
///   `live.dial[2]` (Delay, ms) uit de blob. Na `del` (de vertraging) telt een `metro 1` tot de
///   overgangsduur; elke 50 tellen zet `scale 0 duur huidig doel` het tempo, aan het eind het doel.
///
/// Geeft (tempo, overgang in ms, vertraging in ms).
pub fn tempo_changer(device: Node<'_>) -> Option<(f64, f64, f64)> {
    let b = blob(device);
    let (bpm, ramp, delay) = match blob_num(&b, "live.dial") {
        Some(bpm) => (bpm, blob_num(&b, "live.dial[1]").unwrap_or(0.0), blob_num(&b, "live.dial[2]").unwrap_or(0.0)),
        None => (param(device, "Multi Sample Cycle Length")?, 0.0, 0.0),
    };
    ((20.0..=999.0).contains(&bpm) && ramp.is_finite() && delay.is_finite()).then_some((bpm, ramp.clamp(0.0, 60_000.0), delay.clamp(0.0, 60_000.0)))
}

/// Waarde van een Max-parameter met deze naam (`MxDIntParameter` e.d.).
pub fn param(device: Node<'_>, name: &str) -> Option<f64> {
    let list = device.child("ParameterList")?;
    list.subtree().find(|n| n.tag().starts_with("MxD") && n.val("Name") == Some(name)).and_then(|n| n.val_f64("Timeable/Manual"))
}

const PROJECT_CONTROL_SWITCHES: [&str; 8] = ["live.text[8]", "live.text[27]", "live.text[29]", "live.text[35]", "live.text[33]", "live.text[25]", "live.text[31]", "live.text[10]"];
const PROJECT_CONTROL_RESETS: [(&str, &str, bool); 2] = [("live.text[27]", "umenu[5]", true), ("live.text[29]", "umenu[6]", false)];

pub(super) fn project_control_action_parameter(name: &str) -> bool {
    matches!(name, "live.text[8]" | "umenu" | "umenu[1]" | "live.text[33]" | "umenu[8]" | "live.dial[3]") || PROJECT_CONTROL_RESETS.iter().any(|&(switch, menu, _)| switch == name || menu == name)
}

/// Wat een triggermenu van Project Control kiest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trigger {
    Note(u8),
    Event(ControlEvent),
    /// "On Select Track": een spoor kiezen in Ableton; bestaat niet in PadPlay.
    SelectTrack,
    /// Een noot of CC zonder plek op de Launchpad.
    Unknown,
}

/// Menu's met offset 5 beginnen met vijf gebeurtenissen, menu's met offset 2 met twee.
///
/// Uit de patch (statisch gelezen, alle vijf lokale versies van Project Control): elk triggerblok
/// stuurt de menu-index naar `sel 0` (afspeelstart), `sel 1` (afspeelstop), `sel 2` (beide),
/// `sel 3` (paginawissel, `r globalpageset`) en `sel 4` (spoorkeuze, `selected_track`), en
/// tegelijk naar `- 2`/`- 5` voor de noot. Ook in het transportblok (offset 2), waar het menu maar
/// twee gebeurtenisitems toont ("On Page Change", "On Select Track"). Daar start index 0 dus bij
/// afspeelstart en index 1 bij afspeelstop, ondanks de tekst; index 2–4 zijn naast de noten 0–2
/// (zonder knop op de Launchpad) ook "beide", paginawissel en spoorkeuze.
fn project_control_trigger(menu: f64, offset: u16) -> Trigger {
    if menu.fract() != 0.0 || menu < 0.0 {
        return Trigger::Unknown;
    }
    let events: &[Option<ControlEvent>] = &[Some(ControlEvent::PlaybackStart), Some(ControlEvent::PlaybackStop), Some(ControlEvent::PlaybackStartStop), Some(ControlEvent::PageChange), None];
    match events.get(menu as usize) {
        Some(Some(e)) => Trigger::Event(*e),
        Some(None) => Trigger::SelectTrack,
        None => project_control_note(menu, offset).map_or(Trigger::Unknown, Trigger::Note),
    }
}

/// Na de gebeurtenis-items volgen 128 noten en 128 CC's.
/// Alleen bekende knopposities kunnen als PadPlay-bediening werken.
fn project_control_note(menu: f64, offset: u16) -> Option<u8> {
    if menu.fract() != 0.0 || !(f64::from(offset)..f64::from(offset + 256)).contains(&menu) {
        return None;
    }
    let input = menu as u16 - offset;
    if input < 128 {
        let note = input as u8;
        return note_to_pad(note).map(|_| note);
    }
    let pad = Pad::from_index(usize::from(input - 128))?;
    // De Launchpad stuurt het speelveld als noten; alleen randknoppen sturen CC's.
    (!pad.is_grid()).then(|| pad_to_note(pad)).flatten()
}

/// Lees de opgeslagen functies van Project Control en meld per functie wat ermee gebeurt:
/// nagebootst, niet nodig in PadPlay of ontbrekend. `bpm`: het projecttempo (voor "Reset Tempo").
pub(super) fn project_controls(device: Node<'_>, bpm: f64) -> (Vec<ProjectControl>, Support, String) {
    let b = blob(device);
    let setting = |key: &str| param(device, key).or_else(|| blob_num(&b, key));
    let enabled = |key: &str| setting(key) == Some(1.0);
    if PROJECT_CONTROL_SWITCHES.iter().all(|key| setting(key).is_none()) {
        return (Vec::new(), Support::Unsupported, "opgeslagen instellingen niet gevonden; functies niet nagebootst".to_string());
    }
    if PROJECT_CONTROL_SWITCHES.iter().all(|key| setting(key) == Some(0.0)) {
        return (Vec::new(), Support::NotNeeded, "alle opgeslagen functies staan uit".to_string());
    }
    #[derive(Default)]
    struct Acc {
        controls: Vec<ProjectControl>,
        done: Vec<String>,
        missing: Vec<String>,
        never: Vec<String>,
    }
    impl Acc {
        /// Een functie aan haar trigger hangen; `what` voor de melding.
        fn add(&mut self, what: &str, trigger: Trigger, set: &dyn Fn(&mut ProjectControl)) {
            let key = match trigger {
                Trigger::Note(n) => (n, None),
                Trigger::Event(e) => (0, Some(e)),
                Trigger::SelectTrack => {
                    // `live.observer` op `selected_track`: vuurt alleen als in Ableton zelf een
                    // ander spoor gekozen wordt. In PadPlay is er geen spoorkeuze, dus nooit.
                    self.never.push(format!("{what} bij spoorkeuze (alleen als je in Ableton een ander spoor kiest; dat bestaat niet in PadPlay)"));
                    return;
                }
                Trigger::Unknown => {
                    self.missing.push(format!("{what} (knop zonder plek op de Launchpad)"));
                    return;
                }
            };
            let i = match self.controls.iter().position(|c| (c.note, c.event) == key) {
                Some(i) => i,
                None => {
                    self.controls.push(ProjectControl { note: key.0, event: key.1, ..Default::default() });
                    self.controls.len() - 1
                }
            };
            set(&mut self.controls[i]);
            self.done.push(match key {
                (n, None) => format!("{what} (noot {n})"),
                (_, Some(e)) => format!("{what} ({})", e.name()),
            });
        }
    }
    let mut acc = Acc::default();
    let trigger = |menu: &str, offset| setting(menu).map_or(Trigger::Unknown, |v| project_control_trigger(v, offset));
    for (switch, menu, stop_lights) in PROJECT_CONTROL_RESETS {
        if enabled(switch) {
            let what = if stop_lights { "lichten stoppen" } else { "tellers resetten" };
            acc.add(what, trigger(menu, 5), &|c| {
                c.stop_lights |= stop_lights;
                c.reset_cycles |= !stop_lights;
            });
        }
    }
    if enabled("live.text[8]") {
        // `umenu[1]` (Play Mode) + 1 kiest de uitgang van `gate 3`: 0 = `call start_playing`,
        // 1 = `call stop_playing`, 2 = omschakelen via `table` [1, 0] op `is_playing`.
        let transport = trigger("umenu", 2);
        let mode = setting("umenu[1]");
        let what = match mode {
            Some(0.0) => Some("afspelen starten"),
            Some(1.0) => Some("afspelen stoppen"),
            Some(2.0) => Some("afspelen aan/uit"),
            _ => None,
        };
        match (what, transport) {
            (None, _) => acc.missing.push("afspelen (onbekende stand)".to_string()),
            // Bij afspeelstart of -stop zelf zou het afspelen zichzelf meteen weer stoppen of
            // starten (in de patch 10 ms later); PadPlay voert dat bewust niet uit.
            (Some(what), Trigger::Event(e)) if e != ControlEvent::PageChange => acc.never.push(format!("{what} {} (zou het afspelen direct weer omkeren; niet uitgevoerd)", e.name())),
            (Some(what), _) => acc.add(what, transport, &|c| match mode {
                Some(0.0) => c.start_transport = true,
                Some(1.0) => c.stop_transport = true,
                _ => c.toggle_transport = true,
            }),
        }
    }
    if enabled("live.text[33]") {
        match setting("live.dial[3]").filter(|p| p.fract() == 0.0 && (1.0..=64.0).contains(p)) {
            Some(p) => {
                let page = p as usize - 1;
                acc.add(&format!("naar pagina {}", page + 1), trigger("umenu[8]", 5), &|c| c.reset_page = Some(page));
            }
            None => acc.missing.push("naar pagina (onbekende pagina)".to_string()),
        }
    }
    let Acc { controls, done, mut missing, never } = acc;
    let mut not_needed = never;
    if enabled("live.text[35]") {
        not_needed.push("automatisering weer aan (PadPlay volgt de automatisering altijd)".into());
    }
    if enabled("live.text[25]") {
        not_needed.push("opnemen in Ableton".into());
    }
    if enabled("live.text[31]") {
        // "Reset Tempo" zet het songtempo op `live.dial[2]` (`tempo`-numbox in de patch).
        match setting("live.dial[2]") {
            Some(t) if (t - bpm).abs() < 0.005 => not_needed.push(format!("tempo terugzetten naar {t} BPM (gelijk aan het projecttempo)")),
            Some(t) => missing.push(format!("tempo terugzetten naar {t} BPM (PadPlay verandert het tempo niet vanaf een knop)")),
            None => missing.push("tempo terugzetten (onbekend tempo)".into()),
        }
    }
    if enabled("live.text[10]") {
        not_needed.push("kleurtabel voor Video Palette (niet voor de Launchpad)".into());
    }
    let mut parts = Vec::new();
    if !done.is_empty() {
        parts.push(format!("nagebootst: {}", done.join(", ")));
    }
    if !not_needed.is_empty() {
        parts.push(format!("niet nodig: {}", not_needed.join(", ")));
    }
    if !missing.is_empty() {
        parts.push(format!("ontbreekt: {}", missing.join(", ")));
    }
    let support = if !missing.is_empty() && controls.is_empty() {
        Support::Unsupported
    } else if !controls.is_empty() {
        // De resets zijn nagebootst zoals de patch ze beschrijft, maar niet tegen Ableton gemeten.
        Support::Approximated
    } else {
        Support::NotNeeded
    };
    if parts.is_empty() {
        parts.push("geen bekende functie aan".to_string());
    }
    (controls, support, parts.join("; "))
}

/// Auto-Page: doelpagina (0-gebaseerd) en vertraging.
///
/// Opgeslagen als `live.numbox` = pagina (1-gebaseerd), `live.text[39]` = gesynchroniseerd,
/// `live.numbox[43]` = notenwaarde uit de lijst hieronder, `live.numbox[44]` = milliseconden.
pub fn auto_page(device: Node<'_>) -> Option<(usize, Delay)> {
    let b = blob(device);
    // Wormhole Lite heeft een eigen aan/uit-schakelaar.
    if blob_num(&b, "Enabler_1").is_some_and(|v| v < 0.5) {
        return None;
    }
    let page = blob_num(&b, "live.numbox")?;
    if !(1.0..=64.0).contains(&page) {
        return None;
    }
    let synced = blob_num(&b, "live.text[39]").unwrap_or(1.0) >= 0.5;
    let delay = if synced {
        // 0 Beats, 1/1024, 1/512, 1/256, 1/128, 1/64, 1/32, 1/16, 1/8, 1/4, 1/2, 1/1, 2/1, 4/1 (in hele noten).
        const WHOLE: [f64; 14] = [0.0, 1.0 / 1024.0, 1.0 / 512.0, 1.0 / 256.0, 1.0 / 128.0, 1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 0.25, 0.5, 1.0, 2.0, 4.0];
        let i = blob_num(&b, "live.numbox[43]").unwrap_or(0.0).round().clamp(0.0, 13.0) as usize;
        if WHOLE[i] == 0.0 { Delay::None } else { Delay::Beats(WHOLE[i] * 4.0) }
    } else {
        let ms = blob_num(&b, "live.numbox[44]").unwrap_or(0.0).clamp(0.0, 60_000.0);
        if ms == 0.0 { Delay::None } else { Delay::Ms(ms) }
    };
    Some((page as usize - 1, delay))
}

/// Eén directe opdracht naar macro 0. De betekenis van dat doel wordt op het paginarack
/// gecontroleerd. De overige macro's en de vloeiende standen blijven buiten dit profiel.
pub(super) fn twist_page(device: Node<'_>) -> Option<usize> {
    let b = blob(device);
    let enabled = b.get("table[13]")?.as_array()?;
    let smooth = b.get("table[7]")?.as_array()?;
    let targets = b.get("table[1]")?.as_array()?;
    if enabled.len() != 8 || smooth.len() != 8 || targets.len() != 8 || enabled[0].as_u64() != Some(1) || smooth[0].as_u64() != Some(0) || enabled[1..].iter().any(|v| v.as_u64() != Some(0)) {
        return None;
    }
    let page = targets[0].as_u64()?;
    (page < 64).then_some(page as usize)
}

/// Lichtbestandspeler: stilte aan het begin overslaan?
/// MIDI Launcher heeft er een parameter voor (standaard aan); MIDIext niet, dus speelt die het bestand zoals het is.
pub fn skips_silence(device: Node<'_>, patch: &str) -> bool {
    match param(device, "Skip Silence") {
        Some(v) => v >= 0.5,
        None => !patch.to_ascii_lowercase().contains("midiext"),
    }
}

/// MIDIext: de opgeslagen instellingen die PadPlay (nog) niet kan duiden.
/// Geeft (verschuiving "Shift" in noten, afwijkende afspeelkeuze) terug.
pub fn midiext_settings(device: Node<'_>) -> (i32, bool) {
    let shift = param(device, "live.numbox[2]").unwrap_or(0.0).round() as i32;
    let b = blob(device);
    let other = ["live.menu[2]", "live.menu[4]", "live.dial[3]"].iter().any(|k| blob_num(&b, k).is_some_and(|v| v != 0.0)) || blob_num(&b, "live.dial").is_some_and(|v| v != 100.0);
    (shift, other)
}

/// Set Notes: vaste aanslag (= gidskleur) als die aan staat.
pub fn set_notes_velocity(device: Node<'_>) -> Option<u8> {
    let b = blob(device);
    if blob_num(&b, "Set Velocity").unwrap_or(0.0) < 0.5 {
        return None;
    }
    param(device, "Velocity").map(|v| v.round().clamp(1.0, 127.0) as u8)
}

#[cfg(test)]
mod tests {
    #[test]
    fn twist_reads_page_zero_and_preserves_unsupported_macro_modes() {
        let saved = |target, smooth, extra| {
            let json = format!(r#"{{"table[1]":[{target},0,0,0,0,0,0,0],"table[7]":[{smooth},0,0,0,0,0,0,0],"table[13]":[1,{extra},0,0,0,0,0,0]}}"#);
            let hex = json.as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
            let xml = format!("<MxDeviceMidiEffect><MxDBlob><Blob>{hex}</Blob></MxDBlob></MxDeviceMidiEffect>");
            twist_page(Doc::parse(xml.as_bytes(), &Limits::default()).unwrap().root())
        };
        assert_eq!(saved(0, 0, 0), Some(0));
        assert_eq!(saved(7, 0, 0), Some(7));
        assert_eq!(saved(64, 0, 0), None);
        assert_eq!(saved(1, 1, 0), None);
        assert_eq!(saved(1, 0, 1), None);
    }

    #[test]
    fn project_control_decodes_saved_note_and_cc_menus() {
        use super::*;
        use crate::project::{limits::Limits, xml::Doc};

        let saved = r#"{"live.text[8]":[1],"umenu":[221],"umenu[1]":[1],"live.text[27]":[1],"live.text[29]":[1],"live.text[35]":[0],"live.text[33]":[0],"live.text[25]":[0],"live.text[31]":[0],"live.text[10]":[0]}"#;
        let read = |saved: &str, lights: u16, cycles: u16| {
            let hex = saved.as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
            let menu = |name, value| format!(r#"<MxDIntParameter><Name Value="{name}"/><Timeable><Manual Value="{value}"/></Timeable></MxDIntParameter>"#);
            let xml = format!(
                "<MxDeviceMidiEffect><ParameterList><ParameterList>{}{}</ParameterList></ParameterList><MxDBlob><Blob>{hex}</Blob></MxDBlob></MxDeviceMidiEffect>",
                menu("umenu[5]", lights),
                menu("umenu[6]", cycles)
            );
            project_controls(Doc::parse(xml.as_bytes(), &Limits::default()).unwrap().root(), 120.0)
        };
        let (controls, support, note) = read(saved, 33, 224);
        assert_eq!(controls, [ProjectControl { note: 28, stop_lights: true, reset_cycles: true, stop_transport: true, ..Default::default() }]);
        assert_eq!(support, Support::Approximated);
        assert!(note.contains("nagebootst: lichten stoppen (noot 28)"), "{note}");
        assert!(!note.contains("ontbreekt"), "{note}");
        // Afspelen aan/uit op knop 28; menu 3 = bij paginawissel, menu 34 = noot 29.
        let toggle = saved.replace(r#""umenu[1]":[1]"#, r#""umenu[1]":[2]"#);
        let (controls, support, note) = read(&toggle, 3, 34);
        assert_eq!(
            controls,
            [
                ProjectControl { stop_lights: true, event: Some(ControlEvent::PageChange), ..Default::default() },
                ProjectControl { note: 29, reset_cycles: true, ..Default::default() },
                ProjectControl { note: 28, toggle_transport: true, ..Default::default() },
            ]
        );
        assert_eq!(support, Support::Approximated);
        assert!(note.contains("afspelen aan/uit (noot 28)"), "{note}");
        assert!(!note.contains("ontbreekt"), "{note}");
        // Afspelen starten.
        let start = saved.replace(r#""umenu[1]":[1]"#, r#""umenu[1]":[0]"#);
        assert!(read(&start, 33, 33).0.iter().any(|c| c.note == 28 && c.start_transport && !c.stop_transport));
        // Menu 4 = bij spoorkeuze in Ableton: komt in PadPlay nooit voor, dus niet nodig.
        let only_reset = saved.replace(r#""live.text[8]":[1]"#, r#""live.text[8]":[0]"#);
        let (controls, support, note) = read(&only_reset, 4, 4);
        assert!(controls.is_empty());
        assert_eq!(support, Support::NotNeeded);
        assert!(note.contains("bij spoorkeuze"), "{note}");
        assert_eq!(read(&saved.replace("[1]", "[0]"), 33, 33).1, Support::NotNeeded);
        assert_eq!(read("{}", 33, 33).1, Support::Unsupported);
    }

    #[test]
    fn project_control_transport_menu_follows_the_patch_selectors() {
        // Het transportmenu toont maar twee gebeurtenissen, maar de patch kiest met `sel 0`..`sel 4`
        // dezelfde als de andere blokken: 0 = afspeelstart, 1 = afspeelstop, 3 = paginawissel.
        assert_eq!(project_control_trigger(0.0, 2), Trigger::Event(ControlEvent::PlaybackStart));
        assert_eq!(project_control_trigger(1.0, 2), Trigger::Event(ControlEvent::PlaybackStop));
        assert_eq!(project_control_trigger(3.0, 2), Trigger::Event(ControlEvent::PageChange));
        assert_eq!(project_control_trigger(4.0, 2), Trigger::SelectTrack);
        assert_eq!(project_control_trigger(30.0, 2), Trigger::Note(28));
        assert_eq!(project_control_trigger(33.0, 5), Trigger::Note(28));
        // Afspelen stoppen bij afspeelstart zou zichzelf opheffen: gemeld, niet uitgevoerd.
        let saved = r#"{"live.text[8]":[1],"umenu":[0],"umenu[1]":[1],"live.text[27]":[0],"live.text[29]":[0],"live.text[35]":[0],"live.text[33]":[0],"live.text[25]":[0],"live.text[31]":[1],"live.dial[2]":[128],"live.text[10]":[0]}"#;
        let hex = saved.as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
        let xml = format!("<MxDeviceMidiEffect><MxDBlob><Blob>{hex}</Blob></MxDBlob></MxDeviceMidiEffect>");
        let doc = Doc::parse(xml.as_bytes(), &Limits::default()).unwrap();
        let (controls, support, note) = project_controls(doc.root(), 128.0);
        assert!(controls.is_empty());
        assert_eq!(support, Support::NotNeeded);
        assert!(note.contains("afspelen stoppen bij afspeelstart"), "{note}");
        assert!(note.contains("tempo terugzetten naar 128 BPM (gelijk aan het projecttempo)"), "{note}");
        // Een ander tempo kan PadPlay niet vanaf een knop zetten.
        let (_, support, note) = project_controls(doc.root(), 120.0);
        assert_eq!(support, Support::Unsupported);
        assert!(note.contains("ontbreekt: tempo terugzetten naar 128 BPM"), "{note}");
    }

    #[test]
    fn project_control_reset_to_page_and_functions_that_are_not_needed() {
        use crate::project::{limits::Limits, xml::Doc};
        let saved =
            r#"{"live.text[8]":[0],"live.text[27]":[0],"live.text[29]":[0],"live.text[33]":[1],"live.dial[3]":[3],"live.text[35]":[1],"live.text[25]":[0],"live.text[31]":[1],"live.text[10]":[1]}"#;
        let hex = saved.as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
        let xml = format!(
            r#"<MxDeviceMidiEffect><ParameterList><ParameterList><MxDIntParameter><Name Value="umenu[8]"/><Timeable><Manual Value="34"/></Timeable></MxDIntParameter></ParameterList></ParameterList><MxDBlob><Blob>{hex}</Blob></MxDBlob></MxDeviceMidiEffect>"#
        );
        let (controls, support, note) = project_controls(Doc::parse(xml.as_bytes(), &Limits::default()).unwrap().root(), 120.0);
        assert_eq!(controls, [ProjectControl { note: 29, reset_page: Some(2), ..Default::default() }]);
        assert_eq!(support, Support::Approximated);
        assert!(note.contains("naar pagina 3 (noot 29)"), "{note}");
        assert!(note.contains("niet nodig: automatisering weer aan"), "{note}");
        assert!(note.contains("tempo terugzetten"), "{note}");
        assert!(note.contains("kleurtabel"), "{note}");
    }

    use super::*;
    use crate::project::limits::Limits;
    use crate::project::xml::Doc;

    /// Handmatig: Project Control-instellingen uit uitgepakte Live Sets (pad in PADPLAY_PC_DIR).
    #[test]
    #[ignore]
    fn dump_project_control_settings() {
        let Ok(dir) = std::env::var("PADPLAY_PC_DIR") else { return };
        let keys = [
            "live.text[8]",
            "umenu",
            "umenu[1]",
            "live.text[27]",
            "umenu[5]",
            "live.text[29]",
            "umenu[6]",
            "live.text[35]",
            "umenu[9]",
            "live.text[33]",
            "umenu[8]",
            "live.dial[3]",
            "live.text[25]",
            "umenu[3]",
            "live.text[31]",
            "umenu[7]",
            "live.dial[2]",
            "live.text[10]",
            "umenu[10]",
        ];
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(f.path()) else { continue };
            let Ok(doc) = Doc::parse(&bytes, &Limits::default()) else { continue };
            for d in doc.root().subtree().filter(|n| n.tag().starts_with("MxDevice") && crate::project::ableton::device_name(*n).starts_with("Project Control")) {
                let b = blob(d);
                let vals: Vec<String> = keys.iter().map(|k| format!("{k}={:?}", param(d, k).or_else(|| blob_num(&b, k)))).collect();
                println!("{}: {}", f.file_name().to_string_lossy(), vals.join(" "));
            }
        }
    }

    fn hex(s: &str) -> String {
        s.bytes().map(|b| format!("{b:02X}")).collect::<String>() + "00"
    }

    fn device(json: &str, params: &str) -> Doc {
        let xml =
            format!(r#"<MxDeviceMidiEffect><ParameterList>{params}</ParameterList><BlobSlot><Value><MxDBlob Id="1"><Blob>{}</Blob></MxDBlob></Value></BlobSlot></MxDeviceMidiEffect>"#, hex(json));
        Doc::parse(xml.as_bytes(), &Limits::default()).unwrap()
    }

    #[test]
    fn auto_page_delay_from_saved_state() {
        // Uit Bilewater: pagina 2, 1/16 gesynchroniseerd.
        let d = device(r#"{"Release Trigger":[1],"live.numbox":[2],"live.numbox[43]":[7],"live.numbox[44]":[25],"live.text[39]":[1]}"#, "");
        assert_eq!(auto_page(d.root()), Some((1, Delay::Beats(0.25))));
        let d = device(r#"{"live.numbox":[3],"live.numbox[43]":[10],"live.text[39]":[1]}"#, "");
        assert_eq!(auto_page(d.root()), Some((2, Delay::Beats(2.0))));
        let d = device(r#"{"live.numbox":[4],"live.numbox[44]":[125],"live.text[39]":[0]}"#, "");
        assert_eq!(auto_page(d.root()), Some((3, Delay::Ms(125.0))));
        let d = device(r#"{"live.numbox":[0]}"#, "");
        assert_eq!(auto_page(d.root()), None);
        // Wormhole Lite (xenogenesis): zelfde velden plus een aan/uit-schakelaar.
        let d = device(r#"{"Enabler_1":[1],"live.numbox":[2],"live.numbox[43]":[7],"live.numbox[44]":[25],"live.text[39]":[1]}"#, "");
        assert_eq!(auto_page(d.root()), Some((1, Delay::Beats(0.25))));
        let d = device(r#"{"Enabler_1":[0],"live.numbox":[2],"live.numbox[43]":[7],"live.text[39]":[1]}"#, "");
        assert_eq!(auto_page(d.root()), None);
    }

    #[test]
    fn midi_fire_requires_the_known_single_file_profile() {
        let parameters = |remix| {
            format!(
                r#"<MxDIntParameter><Name Value="remix_active"/><Timeable><Manual Value="{remix}"/></Timeable></MxDIntParameter>
                   <MxDIntParameter><Name Value="colors_in_value"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>
                   <MxDIntParameter><Name Value="colors_out_value"/><Timeable><Manual Value="1"/></Timeable></MxDIntParameter>
                   <MxDFullFileDrop><Name Value="live.drop[23]"/></MxDFullFileDrop>"#
            )
        };
        let name = "LaunchpadLights_MIDIFire_1.0b";
        let d = device("{}", &parameters(0));
        assert_eq!(midi_fire_file(d.root(), name).unwrap().val("Name"), Some("live.drop[23]"));
        assert_eq!(adapter(d.root(), name).support, Support::Approximated);
        assert!(midi_fire_file(d.root(), "MIDIFire v2").is_none());
        let remix = device("{}", &parameters(1));
        assert!(midi_fire_file(remix.root(), name).is_none());
        assert_eq!(adapter(remix.root(), name).support, Support::Unsupported);
    }

    #[test]
    fn midiext_settings_and_silence() {
        // Senorita: Shift 0, standaardinstellingen; 6 van de 55 hebben live.menu[4] = 1.
        let shift = r#"<MxDIntParameter><Name Value="live.numbox[2]"/><Timeable><Manual Value="0"/></Timeable></MxDIntParameter>"#;
        let d = device(r#"{"live.dial[3]":[0],"live.menu[2]":[0],"live.menu[4]":[0],"live.dial":[100]}"#, shift);
        assert_eq!(midiext_settings(d.root()), (0, false));
        assert!(!skips_silence(d.root(), "MIDIext3.0-1"));
        assert!(skips_silence(d.root(), "MIDI Launcher"));
        let d = device(r#"{"live.dial[3]":[0],"live.menu[2]":[0],"live.menu[4]":[1],"live.dial":[100]}"#, shift);
        assert_eq!(midiext_settings(d.root()), (0, true));
    }

    #[test]
    fn practice_mode_off_is_not_needed() {
        let d = device(r#"{"Practice":[0]}"#, "");
        assert_eq!(adapter(d.root(), "Practice Mode").support, Support::NotNeeded);
        let d = device(r#"{"Practice":[1]}"#, "");
        assert_eq!(adapter(d.root(), "Practice Mode").support, Support::Unknown);
    }

    #[test]
    fn set_notes_and_params() {
        let p = r#"<MxDIntParameter><Name Value="Velocity"/><Timeable><Manual Value="86"/></Timeable></MxDIntParameter>"#;
        let d = device(r#"{"Set Pitch":[0],"Set Velocity":[1]}"#, p);
        assert_eq!(set_notes_velocity(d.root()), Some(86));
        assert_eq!(param(d.root(), "Velocity"), Some(86.0));
        assert_eq!(param(d.root(), "Pitch"), None);
    }

    #[test]
    fn identifies_devices_without_versions() {
        assert_eq!(identify("Page Switcher").kind, Kind::PageSwitcher);
        assert_eq!(identify("Page+Switcher").kind, Kind::PageSwitcher);
        assert_eq!(identify("MIDI+LED+Setup+v5.0.2").kind, Kind::Routing);
        assert_eq!(identify("Multi+Light+v3.0").kind, Kind::MultiLight3);
        assert_eq!(identify("MIDI Launcher-1").kind, Kind::MidiLauncher);
        assert_eq!(identify("Wormhole Lite").kind, Kind::AutoPage);
        assert_eq!(identify("MIDIext3.0-1").kind, Kind::MidiLauncher);
        assert_eq!(identify("Iris").kind, Kind::Iris);
        assert_eq!(identify("MultiMIDI4.0").kind, Kind::MultiMidi);
        assert_eq!(identify("Multi Effect").kind, Kind::MultiEffect);
        assert_eq!(identify("Irish Lights").kind, Kind::Unknown);
        assert_eq!(identify("Input Manager v8.2").kind, Kind::Routing);
        assert_eq!(identify("MIDI+LED+Setup+v5.0.2").support, Support::Approximated);
        assert_eq!(identify("Eyedrop v1.0.5").support, Support::NotNeeded);
        assert_eq!(identify("Top Lights").kind, Kind::TopLights);
        assert_eq!(identify("TopLights2.1.3").kind, Kind::TopLights);
        assert_eq!(identify("Top Lights").support, Support::Native);
        assert_eq!(identify("Resonator v3.0.1").support, Support::Unsupported);
        assert_eq!(identify("Iets Anders").support, Support::Unknown);
    }
}
