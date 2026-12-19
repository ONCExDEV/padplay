//! Kiezen welke MIDI-poorten bij de Launchpad horen.
//!
//! Lastig punt: nieuwere modellen hebben meerdere USB-MIDI-interfaces (DAW / MIDI / DIN),
//! en hoe die heten verschilt per besturingssysteem en Windows-instelling:
//! - Windows klassiek: `LPMiniMK3 MIDI` (1e interface = DAW!) en `MIDIIN2 (LPMiniMK3 MIDI)` (2e = MIDI)
//! - Windows nieuw / macOS / Linux: namen bevatten "DAW" / "MIDI" / "DIN" (of afgekort "DA"/"MI").

use super::model::Model;

/// Alleen voor de ontwikkelaar: een proefrit laat de aangesloten apparaten met rust, zodat iemand
/// anders er ondertussen gewoon op kan spelen.
pub fn midi_off() -> bool {
    cfg!(feature = "tour") && std::env::var_os("PADPLAY_NO_MIDI").is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortChoice {
    pub model: Model,
    pub out_name: String,
    pub in_names: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Daw,
    Midi,
    Din,
    Live,
    Standalone,
    Unknown,
}

fn compact(name: &str) -> String {
    name.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Interfacenummer uit klassieke Windows-namen: "MIDIIN2 (..)" → 2, anders 1.
fn interface_number(name: &str) -> u32 {
    let lower = name.trim().to_ascii_lowercase();
    for prefix in ["midiin", "midiout"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>()
                && rest[digits.len()..].trim_start().starts_with('(')
            {
                return n;
            }
        }
    }
    1
}

/// Tweede apparaat van hetzelfde type ("2- Naam" of "Naam (2)").
fn is_secondary_unit(name: &str) -> bool {
    let inner = name.rsplit('(').next().unwrap_or(name).trim_start();
    let starts = |s: &str| {
        let mut it = s.chars();
        matches!((it.next(), it.next()), (Some(d), Some('-')) if d.is_ascii_digit() && d != '1')
    };
    starts(name.trim_start()) || starts(inner) || name.contains("(2)") || name.contains("(3)")
}

fn role(name: &str) -> Role {
    let c = compact(name);
    // Linux kapt namen af op 31 tekens: "...LPMiniMK3 DA" / "...LPMiniMK3 MI".
    let ends = |s: &str| c.ends_with(s);
    if c.contains("daw") || ends("da") {
        Role::Daw
    } else if c.contains("din") {
        Role::Din
    } else if c.contains("standalone") {
        Role::Standalone
    } else if c.contains("liveport") || c.ends_with("live") {
        Role::Live
    } else if has_explicit_midi(&c) {
        Role::Midi
    } else {
        Role::Unknown
    }
}

fn has_explicit_midi(c: &str) -> bool {
    // "lpminimk3midi" bevat altijd "midi"; dat zegt pas iets als er ook DAW-namen bestaan.
    c.contains("midi") || c.ends_with("mi")
}

/// Kies de lichtpoort (uitvoer) en de invoerpoorten voor het eerste gevonden Launchpad.
pub fn choose(inputs: &[String], outputs: &[String], prefer: Option<Model>) -> Option<PortChoice> {
    let mut models: Vec<Model> = outputs.iter().filter_map(|n| Model::detect(n)).collect();
    models.dedup();
    let model = match prefer {
        Some(m) if models.contains(&m) => m,
        _ => *Model::ALL.iter().find(|m| models.contains(m))?,
    };
    let outs: Vec<&String> = outputs.iter().filter(|n| Model::detect(n) == Some(model)).collect();
    let ins: Vec<&String> = inputs.iter().filter(|n| Model::detect(n) == Some(model)).collect();
    let out = pick(model, &outs)?;
    let in_names = pick_inputs(model, &ins);
    Some(PortChoice { model, out_name: out.clone(), in_names })
}

fn primary_units<'a>(names: &[&'a String]) -> Vec<&'a String> {
    let primary: Vec<&String> = names.iter().copied().filter(|n| !is_secondary_unit(n)).collect();
    if primary.is_empty() { names.to_vec() } else { primary }
}

fn pick<'a>(model: Model, names: &[&'a String]) -> Option<&'a String> {
    let names = primary_units(names);
    if names.is_empty() {
        return None;
    }
    if names.len() == 1 {
        return Some(names[0]);
    }
    let roles: Vec<Role> = names.iter().map(|n| role(n)).collect();
    let has_named_roles = roles.iter().any(|r| matches!(r, Role::Daw | Role::Din | Role::Live | Role::Standalone));
    let by_number = |n: u32| names.iter().copied().find(|x| interface_number(x) == n);
    match model {
        Model::MiniMk3 | Model::X | Model::ProMk3 => {
            if has_named_roles {
                if let Some(i) = roles.iter().position(|r| *r == Role::Midi) {
                    return Some(names[i]);
                }
                if let Some(i) = roles.iter().position(|r| *r == Role::Unknown) {
                    return Some(names[i]);
                }
            }
            // Klassieke Windows-namen: Mini MK3/X → 2e interface, Pro MK3 → 1e interface.
            let wanted = if model == Model::ProMk3 { 1 } else { 2 };
            by_number(wanted).or(Some(names[0]))
        }
        Model::Pro => {
            if let Some(i) = roles.iter().position(|r| *r == Role::Standalone) {
                return Some(names[i]);
            }
            by_number(2).or(Some(names[0]))
        }
        _ => Some(names[0]),
    }
}

fn pick_inputs(model: Model, names: &[&String]) -> Vec<String> {
    let names = primary_units(names);
    let roles: Vec<Role> = names.iter().map(|n| role(n)).collect();
    let has_named_roles = roles.iter().any(|r| matches!(r, Role::Daw | Role::Din | Role::Live | Role::Standalone));
    if has_named_roles && let Some(p) = pick(model, &names) {
        return vec![p.clone()];
    }
    // Onduidelijk welke het is: luister naar alle interfaces behalve de DIN-poort van de Pro.
    names.iter().filter(|n| !(model == Model::Pro && interface_number(n) == 3)).map(|s| (*s).clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn windows_classic_mini_mk3() {
        let ins = s(&["LPMiniMK3 MIDI", "MIDIIN2 (LPMiniMK3 MIDI)", "Some Keyboard"]);
        let outs = s(&["Microsoft GS Wavetable Synth", "LPMiniMK3 MIDI", "MIDIOUT2 (LPMiniMK3 MIDI)"]);
        let c = choose(&ins, &outs, None).unwrap();
        assert_eq!(c.model, Model::MiniMk3);
        assert_eq!(c.out_name, "MIDIOUT2 (LPMiniMK3 MIDI)");
        assert_eq!(c.in_names.len(), 2);
    }

    #[test]
    fn named_roles_mini_mk3() {
        let ins = s(&["LPMiniMK3 DAW Out", "LPMiniMK3 MIDI Out"]);
        let outs = s(&["LPMiniMK3 DAW In", "LPMiniMK3 MIDI In"]);
        let c = choose(&ins, &outs, None).unwrap();
        assert_eq!(c.out_name, "LPMiniMK3 MIDI In");
        assert_eq!(c.in_names, vec!["LPMiniMK3 MIDI Out".to_string()]);
    }

    #[test]
    fn linux_truncated_names() {
        let ins = s(&["Launchpad Mini MK3 LPMiniMK3 DA", "Launchpad Mini MK3 LPMiniMK3 MI"]);
        let outs = ins.clone();
        let c = choose(&ins, &outs, None).unwrap();
        assert_eq!(c.out_name, "Launchpad Mini MK3 LPMiniMK3 MI");
    }

    #[test]
    fn windows_classic_pro_mk3_and_x() {
        let outs = s(&["LPProMK3 MIDI", "MIDIOUT2 (LPProMK3 MIDI)", "MIDIOUT3 (LPProMK3 MIDI)"]);
        let c = choose(&[], &outs, None).unwrap();
        assert_eq!(c.out_name, "LPProMK3 MIDI");
        let outs = s(&["LPX MIDI", "MIDIOUT2 (LPX MIDI)"]);
        let c = choose(&[], &outs, None).unwrap();
        assert_eq!((c.model, c.out_name.as_str()), (Model::X, "MIDIOUT2 (LPX MIDI)"));
    }

    #[test]
    fn pro_and_single_port_models() {
        let outs = s(&["Launchpad Pro", "MIDIOUT2 (Launchpad Pro)", "MIDIOUT3 (Launchpad Pro)"]);
        let ins = s(&["Launchpad Pro", "MIDIIN2 (Launchpad Pro)", "MIDIIN3 (Launchpad Pro)"]);
        let c = choose(&ins, &outs, None).unwrap();
        assert_eq!(c.out_name, "MIDIOUT2 (Launchpad Pro)");
        assert!(!c.in_names.iter().any(|n| n.contains("MIDIIN3")));
        let c = choose(&s(&["Launchpad S"]), &s(&["Launchpad S"]), None).unwrap();
        assert_eq!(c.model, Model::S);
    }

    #[test]
    fn prefers_mk3_and_first_unit() {
        let outs = s(&["Launchpad S", "LPMiniMK3 MIDI", "MIDIOUT2 (LPMiniMK3 MIDI)", "MIDIOUT3 (2- LPMiniMK3 MIDI)"]);
        let c = choose(&[], &outs, None).unwrap();
        assert_eq!(c.model, Model::MiniMk3);
        assert_eq!(c.out_name, "MIDIOUT2 (LPMiniMK3 MIDI)");
        let c = choose(&[], &outs, Some(Model::S)).unwrap();
        assert_eq!(c.model, Model::S);
    }

    #[test]
    fn nothing_found() {
        assert!(choose(&s(&["Keyboard"]), &s(&["Microsoft GS Wavetable Synth"]), None).is_none());
    }
}
