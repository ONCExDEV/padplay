//! De knoppen boven en rechts van de Launchpad: elke knop heeft een instelbare actie,
//! apart voor de speelmodi en voor Jam.

use super::Mode;
use crate::device::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ButtonAction {
    None,
    Restart,
    PlayPause,
    Stop,
    PrevSong,
    NextSong,
    Mode(Mode),
    NextMode,
    /// Pagina 1..8 (0-gebaseerd).
    Page(u8),
    PagePrev,
    PageNext,
    /// Loopspoor 1..4 (0-gebaseerd).
    Loop(u8),
    /// Alle loops dempen / weer aan.
    LoopsMute,
    LoopsClear,
    Metronome,
    Quantize,
    Demo,
}

impl ButtonAction {
    /// Alle acties die je kunt kiezen (voor de instellingen).
    pub fn choices() -> Vec<ButtonAction> {
        let mut v = vec![
            ButtonAction::None,
            ButtonAction::Restart,
            ButtonAction::PlayPause,
            ButtonAction::Stop,
            ButtonAction::PrevSong,
            ButtonAction::NextSong,
        ];
        v.extend(Mode::ALL.iter().map(|m| ButtonAction::Mode(*m)));
        v.push(ButtonAction::NextMode);
        v.extend((0..8).map(ButtonAction::Page));
        v.extend([ButtonAction::PagePrev, ButtonAction::PageNext]);
        v.extend((0..4).map(ButtonAction::Loop));
        v.extend([ButtonAction::LoopsMute, ButtonAction::LoopsClear, ButtonAction::Metronome, ButtonAction::Quantize, ButtonAction::Demo]);
        v
    }

    pub fn name(self) -> String {
        match self {
            ButtonAction::None => "Niets".into(),
            ButtonAction::Restart => "Opnieuw beginnen".into(),
            ButtonAction::PlayPause => "Start / pauze".into(),
            ButtonAction::Stop => "Stop".into(),
            ButtonAction::PrevSong => "Vorig liedje".into(),
            ButtonAction::NextSong => "Volgend liedje".into(),
            ButtonAction::Mode(m) => format!("Modus: {}", m.name()),
            ButtonAction::NextMode => "Volgende modus".into(),
            ButtonAction::Page(p) => format!("Pagina {}", p + 1),
            ButtonAction::PagePrev => "Vorige pagina".into(),
            ButtonAction::PageNext => "Volgende pagina".into(),
            ButtonAction::Loop(i) => format!("Loop {}", i + 1),
            ButtonAction::LoopsMute => "Loops dempen / aan".into(),
            ButtonAction::LoopsClear => "Loops wissen".into(),
            ButtonAction::Metronome => "Metronoom".into(),
            ButtonAction::Quantize => "Kwantiseren wisselen".into(),
            ButtonAction::Demo => "Demo aan / uit".into(),
        }
    }

    /// Kort label voor de knop op het scherm.
    pub fn short(self) -> String {
        match self {
            ButtonAction::Page(p) => format!("{}", p + 1),
            ButtonAction::Loop(i) => format!("L{}", i + 1),
            ButtonAction::PagePrev => "‹".into(),
            ButtonAction::PageNext => "›".into(),
            ButtonAction::LoopsMute => "M".into(),
            ButtonAction::LoopsClear => "C".into(),
            ButtonAction::Metronome => "♩".into(),
            ButtonAction::Quantize => "Q".into(),
            ButtonAction::Demo => "D".into(),
            _ => String::new(),
        }
    }

    /// Basiskleur van het lampje.
    pub fn color(self) -> Rgb {
        match self {
            ButtonAction::None => Rgb::BLACK,
            ButtonAction::Restart => Rgb::ORANGE,
            ButtonAction::PlayPause => Rgb::GREEN,
            ButtonAction::Stop => Rgb::RED,
            ButtonAction::PrevSong | ButtonAction::NextSong => Rgb::BLUE,
            ButtonAction::Mode(m) => m.color(),
            ButtonAction::NextMode => Rgb::WHITE,
            ButtonAction::Page(_) | ButtonAction::PagePrev | ButtonAction::PageNext => Rgb::new(200, 200, 255),
            ButtonAction::Loop(_) => Rgb::new(255, 60, 60),
            ButtonAction::LoopsMute | ButtonAction::LoopsClear => Rgb::new(255, 120, 0),
            ButtonAction::Metronome => Rgb::new(0, 220, 120),
            ButtonAction::Quantize => Rgb::new(0, 160, 255),
            ButtonAction::Demo => Rgb::new(255, 0, 200),
        }
    }
}

/// Een complete knoppen-indeling.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonMap {
    pub play_top: [ButtonAction; 8],
    pub play_right: [ButtonAction; 8],
    pub jam_top: [ButtonAction; 8],
    pub jam_right: [ButtonAction; 8],
}

impl Default for ButtonMap {
    fn default() -> Self {
        Self::standard()
    }
}

fn modes_top() -> [ButtonAction; 8] {
    use ButtonAction as A;
    [A::Restart, A::PlayPause, A::PrevSong, A::NextSong, A::Mode(Mode::Song), A::Mode(Mode::Rhythm), A::Mode(Mode::Follow), A::Mode(Mode::Free)]
}

fn pages_right() -> [ButtonAction; 8] {
    std::array::from_fn(|i| ButtonAction::Page(i as u8))
}

impl ButtonMap {
    pub const PRESETS: [&'static str; 3] = ["Standaard", "Looper", "Alleen pagina's"];

    /// Bovenrij: bediening en modi. Rechts: pagina's; in Jam loops + metronoom.
    pub fn standard() -> Self {
        use ButtonAction as A;
        Self {
            play_top: modes_top(),
            play_right: pages_right(),
            jam_top: modes_top(),
            jam_right: [A::Loop(0), A::Loop(1), A::Loop(2), A::Loop(3), A::LoopsMute, A::Metronome, A::PagePrev, A::PageNext],
        }
    }

    /// Jam met de loops op de bovenrij, zodat rechts alle pagina's blijven.
    pub fn looper() -> Self {
        use ButtonAction as A;
        Self {
            play_top: modes_top(),
            play_right: pages_right(),
            jam_top: [A::Loop(0), A::Loop(1), A::Loop(2), A::Loop(3), A::LoopsMute, A::LoopsClear, A::Metronome, A::NextMode],
            jam_right: pages_right(),
        }
    }

    /// Rechts altijd pagina's, ook in Jam.
    pub fn pages_only() -> Self {
        Self { play_top: modes_top(), play_right: pages_right(), jam_top: modes_top(), jam_right: pages_right() }
    }

    pub fn preset(i: usize) -> Self {
        match i {
            1 => Self::looper(),
            2 => Self::pages_only(),
            _ => Self::standard(),
        }
    }

    pub fn top(&self, jam: bool) -> &[ButtonAction; 8] {
        if jam { &self.jam_top } else { &self.play_top }
    }

    pub fn right(&self, jam: bool) -> &[ButtonAction; 8] {
        if jam { &self.jam_right } else { &self.play_right }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_roundtrip() {
        for i in 0..ButtonMap::PRESETS.len() {
            let m = ButtonMap::preset(i);
            let s = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<ButtonMap>(&s).unwrap(), m);
        }
        // Elke preset heeft een manier om van modus te wisselen in Jam.
        for i in 0..ButtonMap::PRESETS.len() {
            let m = ButtonMap::preset(i);
            assert!(m.jam_top.iter().chain(m.jam_right.iter()).any(|a| matches!(a, ButtonAction::Mode(_) | ButtonAction::NextMode)));
        }
        assert!(ButtonAction::choices().len() > 25);
    }
}
