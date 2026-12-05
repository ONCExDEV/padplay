//! Adapters voor Max for Live-devices die in Launchpad-projecten voorkomen.
//!
//! PadPlay voert nooit Max-patches uit. Het gedrag hieronder is afgeleid uit de opgeslagen
//! instellingen in de Live Set en uit wat de devices aantoonbaar doen; elk device krijgt een
//! eerlijke status (nagebootst, benaderd, niet nodig, niet ondersteund of onbekend).

use super::model::{Delay, Depth, Support};
use super::xml::Node;
use serde_json::Value;

/// Wat PadPlay met een device doet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Paginaknoppen (rechterkolom) wisselen van pagina.
    PageSwitcher,
    /// Na een druk (met vertraging) naar een vaste pagina.
    AutoPage,
    /// Speelt een lichtbestand af bij een druk.
    MidiLauncher,
    /// Lagen van lichteffecten (benaderd: laatste kleur wint).
    Depths,
    /// Gegenereerde rimpel-/golfeffecten; alleen bekende v3.0-vormen worden benaderd (zie `resonator`).
    Resonator,
    /// Iris: gegenereerde kleureffecten uit kleurtabellen; niet nagebootst.
    Iris,
    /// Kiest welke pads naar de Resonator gaan; hoort daarbij.
    GridFilter,
    /// Zet toonhoogte/aanslag van tutorialnoten (de gidskleur).
    SetNotes,
    /// Invoer/uitvoer/apparaatinstellingen: PadPlay regelt de Launchpad zelf.
    Routing,
    /// Projectbediening (Ableton-transport, opnemen, maskers …); niet uitgevoerd.
    ProjectControl,
    /// Oefenschakelaar in het project; alleen bekend in de uit-stand (dan doet hij niets).
    PracticeMode,
    /// Eigen kleurtabel voor video; niet gebruikt.
    VideoPalette,
    /// Meerdere lichtbestanden op één pad (`dropfile1`, `dropfile2` …), per druk het volgende.
    MultiMidi,
    /// Vóór een Instrument Rack: per druk de volgende keten (round-robin over samples).
    MultiEffect,
    Unknown,
}

pub struct Adapter {
    pub kind: Kind,
    pub support: Support,
    pub note: &'static str,
}

/// Herken een Max-device aan de bestandsnaam van de patch (zonder versie-eisen).
pub fn identify(patch: &str) -> Adapter {
    let p = patch.to_ascii_lowercase();
    let has = |s: &str| p.contains(s);
    let (kind, support, note) = if has("page switcher") {
        (Kind::PageSwitcher, Support::Native, "paginaknoppen 1–8 in de rechterkolom")
    } else if has("auto-page") || has("auto page") {
        (Kind::AutoPage, Support::Native, "automatisch naar een pagina na een druk, met vertraging")
    } else if has("wormhole") {
        // Zelfde opgeslagen instellingen als Auto-Page (pagina, notenwaarde, ms, sync); in xenogenesis
        // valt elke paginawissel in het arrangement 1/16 na een druk op de pad met dit device.
        (Kind::AutoPage, Support::Native, "na een druk naar een vaste pagina (zelfde instellingen als Auto-Page)")
    } else if has("multimidi") || has("multi midi") {
        // Afgeleid uit Carol of the BASS: pads met twee lichtbestanden worden twee keer gedrukt en
        // het eerste bestand eindigt waar het tweede begint.
        (Kind::MultiMidi, Support::Approximated, "wisselt per druk naar het volgende lichtbestand (volgorde afgeleid uit het project)")
    } else if has("multi effect") || has("multi-effect") {
        // Afgeleid uit Carol of the BASS: de tweede keten speelt het stuk audio dat precies het
        // drukinterval later in hetzelfde bestand ligt.
        (Kind::MultiEffect, Support::Approximated, "wisselt per druk naar de volgende keten van het Instrument Rack (afgeleid uit het project)")
    } else if has("midi launcher") {
        (Kind::MidiLauncher, Support::Native, "speelt het originele lichtbestand af op het projecttempo")
    } else if has("midiext") {
        // Zelfde rol als MIDI Launcher: per pad een .mid-lichtbestand (MxDFullFileDrop) in hetzelfde
        // formaat (96 ticks per tel, aanslag = paletkleur); gezien in Senorita (Robbie Mendez Remix).
        (Kind::MidiLauncher, Support::Native, "speelt het originele lichtbestand af op het projecttempo")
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
    } else if has("project control") {
        (Kind::ProjectControl, Support::Unsupported, "Ableton-bediening (transport, opnemen, maskers) wordt niet uitgevoerd")
    } else if has("practice mode") {
        (Kind::PracticeMode, Support::Unknown, "oefenschakelaar; wat hij aan doet is onbekend")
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
    let releases = blob_num(&b, "Release Trigger").is_some_and(|v| v >= 0.5);
    if (a.kind == Kind::MultiMidi && releases) || (a.kind == Kind::MultiEffect && !multi_effect_cycles(device)) {
        a.support = Support::Unknown;
        a.note = "afwijkende instellingen (loslaten of geen multi-sample-modus); gedrag onbekend";
    }
    a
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

/// Waarde van een Max-parameter met deze naam (`MxDIntParameter` e.d.).
pub fn param(device: Node<'_>, name: &str) -> Option<f64> {
    let list = device.child("ParameterList")?;
    list.subtree().find(|n| n.tag().starts_with("MxD") && n.val("Name") == Some(name)).and_then(|n| n.val_f64("Timeable/Manual"))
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
    use super::*;
    use crate::project::limits::Limits;
    use crate::project::xml::Doc;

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
        assert_eq!(identify("MIDI Launcher-1").kind, Kind::MidiLauncher);
        assert_eq!(identify("Wormhole Lite").kind, Kind::AutoPage);
        assert_eq!(identify("MIDIext3.0-1").kind, Kind::MidiLauncher);
        assert_eq!(identify("Iris").kind, Kind::Iris);
        assert_eq!(identify("MultiMIDI4.0").kind, Kind::MultiMidi);
        assert_eq!(identify("Multi Effect").kind, Kind::MultiEffect);
        assert_eq!(identify("Irish Lights").kind, Kind::Unknown);
        assert_eq!(identify("Input Manager v8.2").kind, Kind::Routing);
        assert_eq!(identify("Resonator v3.0.1").support, Support::Unsupported);
        assert_eq!(identify("Iets Anders").support, Support::Unknown);
    }
}
