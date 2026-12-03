//! Instellingen die bewaard blijven tussen sessies (%APPDATA%\PadPlay\config.json).

use crate::device::{ManualPorts, Model};
use crate::game::{GameSettings, Mode};
use crate::lights::ShowSettings;
use crate::lights::presets::UserPreset;
use crate::song::Difficulty;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,
    pub difficulty: Difficulty,
    pub game: GameSettings,
    pub show: ShowSettings,
    /// None = automatisch zoeken.
    pub manual_ports: Option<ManualPorts>,
    pub preferred_model: Option<Model>,
    /// None = standaard geluidsuitgang.
    pub audio_device: Option<String>,
    pub volume: f32,
    /// Helderheid van de Launchpad (0..1, alleen X / Mini MK3).
    pub brightness: f32,
    pub last_track: Option<PathBuf>,
    /// Liedjesnaam over de Launchpad laten lopen bij het laden.
    pub scroll_title: bool,
    /// Volgende liedje automatisch laden als een liedje klaar is.
    pub auto_next: bool,
    /// Toetsenbord als Launchpad (rijen 1-8 / QWERTY…).
    pub keyboard_pads: bool,
    /// Eigen lichteffecten die de gebruiker als preset bewaard heeft.
    pub user_presets: Vec<UserPreset>,
    /// Kleuren die de gebruiker onlangs gekozen heeft (Studio).
    pub recent_colors: Vec<crate::device::Rgb>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Song,
            difficulty: Difficulty::Normal,
            game: GameSettings::default(),
            show: ShowSettings::default(),
            manual_ports: None,
            preferred_model: None,
            audio_device: None,
            volume: 0.9,
            brightness: 1.0,
            last_track: None,
            scroll_title: false,
            auto_next: false,
            keyboard_pads: true,
            user_presets: Vec::new(),
            recent_colors: Vec::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        util::data_dir().join("config.json")
    }

    pub fn load() -> Self {
        util::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = util::save_json(&Self::path(), self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults_for_missing_fields() {
        let c = Config { volume: 0.5, mode: Mode::Rhythm, ..Default::default() };
        let s = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back, c);
        // Oud bestand met maar één veld werkt nog.
        let partial: Config = serde_json::from_str(r#"{"volume":0.3}"#).unwrap();
        assert_eq!(partial.volume, 0.3);
        assert_eq!(partial.difficulty, Difficulty::Normal);
    }
}
