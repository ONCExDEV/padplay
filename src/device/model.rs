//! Alle Launchpad-generaties en hun eigenschappen.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Model {
    /// Originele Launchpad (2009), rood/groen, traag.
    Mk1,
    /// Launchpad S (2012), rood/groen.
    S,
    /// Launchpad Mini MK1/MK2 (2013/2015), rood/groen.
    Mini,
    /// Launchpad MK2 (2015), RGB.
    Mk2,
    /// Launchpad Pro (2015), RGB, aanslaggevoelig.
    Pro,
    /// Launchpad X (2019).
    X,
    /// Launchpad Mini MK3 (2019).
    MiniMk3,
    /// Launchpad Pro MK3 (2019).
    ProMk3,
}

/// Welk soort protocol een model spreekt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Rood/groen via note-on/CC (MK1, S, Mini).
    Legacy,
    /// RGB eerste generatie (MK2).
    Mk2,
    /// RGB eerste generatie (Pro).
    Pro,
    /// RGB "MK3-familie" (X, Mini MK3, Pro MK3).
    Mk3,
}

impl Model {
    pub const ALL: [Model; 8] = [
        Model::MiniMk3,
        Model::X,
        Model::ProMk3,
        Model::Mk2,
        Model::Pro,
        Model::Mini,
        Model::S,
        Model::Mk1,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Model::Mk1 => "Launchpad (origineel)",
            Model::S => "Launchpad S",
            Model::Mini => "Launchpad Mini (MK1/MK2)",
            Model::Mk2 => "Launchpad MK2",
            Model::Pro => "Launchpad Pro",
            Model::X => "Launchpad X",
            Model::MiniMk3 => "Launchpad Mini MK3",
            Model::ProMk3 => "Launchpad Pro MK3",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Model::Mk1 | Model::S | Model::Mini => Family::Legacy,
            Model::Mk2 => Family::Mk2,
            Model::Pro => Family::Pro,
            Model::X | Model::MiniMk3 | Model::ProMk3 => Family::Mk3,
        }
    }

    pub fn has_rgb(self) -> bool {
        self.family() != Family::Legacy
    }

    pub fn has_velocity(self) -> bool {
        matches!(self, Model::Pro | Model::X | Model::ProMk3)
    }

    pub fn has_logo(self) -> bool {
        matches!(self, Model::X | Model::MiniMk3 | Model::ProMk3 | Model::Pro)
    }

    /// Heeft knoppen links en onder (x = 0 / y = 0).
    pub fn has_left_and_bottom(self) -> bool {
        matches!(self, Model::Pro | Model::ProMk3)
    }

    /// Byte die na `F0 00 20 29 02` in elk SysEx-bericht staat.
    pub fn sysex_id(self) -> Option<u8> {
        match self {
            Model::Mk2 => Some(0x18),
            Model::Pro => Some(0x10),
            Model::X => Some(0x0C),
            Model::MiniMk3 => Some(0x0D),
            Model::ProMk3 => Some(0x0E),
            _ => None,
        }
    }

    /// Hoeveel MIDI-berichten per seconde het apparaat aankan (ruwe schatting).
    pub fn max_messages_per_second(self) -> u32 {
        match self {
            Model::Mk1 => 350,
            Model::S | Model::Mini => 4000,
            _ => 20000,
        }
    }

    /// Model herkennen aan een MIDI-poortnaam (Windows, macOS en Linux).
    pub fn detect(port_name: &str) -> Option<Model> {
        let n = port_name.to_ascii_lowercase();
        let compact: String = n.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').collect();
        if compact.contains("launchkey") || compact.contains("launchcontrol") || compact.contains("flpad") {
            return None;
        }
        if compact.contains("lpminimk3") || compact.contains("launchpadminimk3") {
            return Some(Model::MiniMk3);
        }
        if compact.contains("lppromk3") || compact.contains("launchpadpromk3") {
            return Some(Model::ProMk3);
        }
        if compact.contains("lpx") || compact.contains("launchpadx") {
            return Some(Model::X);
        }
        if compact.contains("launchpadpro") {
            return Some(Model::Pro);
        }
        if compact.contains("launchpadmk2") {
            return Some(Model::Mk2);
        }
        if compact.contains("launchpadmini") {
            return Some(Model::Mini);
        }
        if compact.contains("launchpads") && !compact.contains("launchpadstudio") {
            return Some(Model::S);
        }
        if compact.contains("launchpad") {
            return Some(Model::Mk1);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_names() {
        assert_eq!(Model::detect("LPMiniMK3 MIDI"), Some(Model::MiniMk3));
        assert_eq!(Model::detect("MIDIIN2 (LPMiniMK3 MIDI)"), Some(Model::MiniMk3));
        assert_eq!(Model::detect("Launchpad Mini MK3 LPMiniMK3 MI 32:1"), Some(Model::MiniMk3));
        assert_eq!(Model::detect("LPX MIDI"), Some(Model::X));
        assert_eq!(Model::detect("MIDIOUT2 (LPX MIDI)"), Some(Model::X));
        assert_eq!(Model::detect("LPProMK3 MIDI"), Some(Model::ProMk3));
        assert_eq!(Model::detect("Launchpad Pro"), Some(Model::Pro));
        assert_eq!(Model::detect("MIDIIN2 (Launchpad Pro)"), Some(Model::Pro));
        assert_eq!(Model::detect("Launchpad MK2"), Some(Model::Mk2));
        assert_eq!(Model::detect("Launchpad Mini"), Some(Model::Mini));
        assert_eq!(Model::detect("2- Launchpad Mini"), Some(Model::Mini));
        assert_eq!(Model::detect("Launchpad S"), Some(Model::S));
        assert_eq!(Model::detect("Launchpad"), Some(Model::Mk1));
        assert_eq!(Model::detect("Microsoft GS Wavetable Synth"), None);
        assert_eq!(Model::detect("Launchkey Mini MK3"), None);
    }
}
