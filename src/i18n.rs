//! Taal van de app: Nederlands of Engels.
//!
//! Beide teksten staan naast elkaar op de plek waar ze gebruikt worden, dus een vertaling kan nooit
//! ontbreken of achterlopen:
//! - `t!("Opslaan", "Save")` geeft een vaste tekst (`&'static str`);
//! - `tf!("{n} van {m}", "{n} of {m}")` is een `String` met waarden erin, zoals `format!`;
//! - `count(n, t!("pad", "pad"), t!("pads", "pads"))` telt met enkelvoud of meervoud.
//!
//! Een vertaalde tekst is alleen om te lezen: bewaar hem nooit als sleutel en vergelijk er niet mee.

/// Vaste tekst in de taal van de app: eerst Nederlands, dan Engels.
#[macro_export]
macro_rules! t {
    ($nl:expr, $en:expr $(,)?) => {
        if $crate::i18n::english() { $en } else { $nl }
    };
}

/// Tekst met waarden erin (zoals `format!`), in de taal van de app: eerst Nederlands, dan Engels.
#[macro_export]
macro_rules! tf {
    ($nl:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::english() { format!($en $(, $($arg)*)?) } else { format!($nl $(, $($arg)*)?) }
    };
}

use serde::{Deserialize, Serialize};

/// De keuze bij Instellingen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// Zoals Windows: Nederlands op een Nederlandse computer, anders Engels.
    #[default]
    System,
    Dutch,
    English,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::System, Language::Dutch, Language::English];

    /// Elke taal staat in zijn eigen taal, zodat je hem altijd terugvindt.
    pub fn name(self) -> &'static str {
        match self {
            Language::System => t!("Zoals Windows", "Same as Windows"),
            Language::Dutch => "Nederlands",
            Language::English => "English",
        }
    }

    /// Wordt het Engels?
    pub fn english(self) -> bool {
        match self {
            Language::System => !windows_is_dutch(),
            Language::Dutch => false,
            Language::English => true,
        }
    }
}

#[cfg(windows)]
fn windows_is_dutch() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    const DUTCH: u16 = 0x13;
    // SAFETY: eenvoudige Win32-aanroep zonder argumenten. De onderste tien bits zijn de taal.
    unsafe { GetUserDefaultUILanguage() & 0x3ff == DUTCH }
}

#[cfg(not(windows))]
fn windows_is_dutch() -> bool {
    false
}

#[cfg(not(test))]
mod now {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ENGLISH: AtomicBool = AtomicBool::new(false);
    pub fn get() -> bool {
        ENGLISH.load(Ordering::Relaxed)
    }
    pub fn set(on: bool) {
        ENGLISH.store(on, Ordering::Relaxed);
    }
}

/// Bij het testen heeft elke test (thread) zijn eigen taal, zodat ze elkaar niet storen.
#[cfg(test)]
mod now {
    use std::cell::Cell;
    thread_local!(static ENGLISH: Cell<bool> = const { Cell::new(false) });
    pub fn get() -> bool {
        ENGLISH.with(Cell::get)
    }
    pub fn set(on: bool) {
        ENGLISH.with(|e| e.set(on));
    }
}

/// Staat de app nu in het Engels?
pub fn english() -> bool {
    now::get()
}

/// De taal zetten; alles wat daarna getekend wordt, staat meteen in die taal.
pub fn set(language: Language) {
    now::set(language.english());
}

/// "1 pad", "3 pads".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_follow_the_chosen_language() {
        let n = 3;
        set(Language::Dutch);
        assert_eq!(t!("Opslaan", "Save"), "Opslaan");
        assert_eq!(tf!("{n} van {}", "{n} of {}", 5), "3 van 5");
        set(Language::English);
        assert_eq!(t!("Opslaan", "Save"), "Save");
        assert_eq!(tf!("{n} van {}", "{n} of {}", 5), "3 of 5");
        assert_eq!(count(1, t!("druk", "press"), t!("drukken", "presses")), "1 press");
        assert_eq!(count(2, t!("druk", "press"), t!("drukken", "presses")), "2 presses");
    }
}
