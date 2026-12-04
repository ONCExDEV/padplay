//! De piano: spelen met het computertoetsenbord (zoals op virtuele-pianosites), de muis, een
//! MIDI-keyboard of de Launchpad. Met sustainpedaal, opnemen, terugspelen en MIDI/WAV-export.
//!
//! Hier staat alles wat zonder scherm te testen is; het tekenen staat in `ui/piano.rs`.

use crate::audio::SongBuffer;
use crate::audio::engine::{Due, GROUP_KEYS, MixCore, OWNER_PIANO, PlayOpts};
use crate::audio::fx::{BUS_PIANO, MasterFx, TrackFx};
use crate::audio::instruments::{NoteCache, Sound, SoundBank, Synth};
use crate::smf;
use crate::util;
use serde::{Deserialize, Serialize};

/// Witte toetsen op het computertoetsenbord, van links naar rechts (36 = 5 octaven + de hoge C).
pub const WHITE_KEYS: &str = "1234567890qwertyuiopasdfghjklzxcvbnm";
/// Wat Shift van een cijfer maakt (Amerikaanse indeling, zoals op de bladmuziek van die sites).
const SHIFTED_DIGITS: &str = ")!@#$%^&*(";

/// Laagste noot van de letters: C2.
pub const LETTER_BASE: u8 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Labels {
    /// De computertoets op elke pianotoets.
    #[default]
    Keys,
    /// De naam van de noot (C4, F#3…).
    Notes,
    None,
}

impl Labels {
    pub const ALL: [Labels; 3] = [Labels::Keys, Labels::Notes, Labels::None];

    pub fn name(self) -> &'static str {
        match self {
            Labels::Keys => "Toetsen",
            Labels::Notes => "Noten",
            Labels::None => "Geen",
        }
    }
}

/// Instellingen van de piano (bewaard in de config).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PianoSettings {
    pub sound: Sound,
    pub labels: Labels,
    /// 88 toetsen (anders 61).
    pub keys88: bool,
    /// De letters een octaaf hoger of lager (−2..2).
    pub octave: i8,
    /// Alles een paar halve tonen hoger of lager (−12..12).
    pub transpose: i8,
    /// Hoe hard toetsen van het computertoetsenbord klinken (1..127).
    pub velocity: u8,
    /// Sustain vast aan (alsof het pedaal ingedrukt blijft).
    pub sustain: bool,
    pub volume: f32,
    pub fx: TrackFx,
    pub master: MasterFx,
    /// Tempo voor de MIDI-export van een opname.
    pub bpm: f32,
}

impl Default for PianoSettings {
    fn default() -> Self {
        Self {
            sound: Sound::Font { bank: 0, patch: 0, name: "Grand Piano".into() },
            labels: Labels::Keys,
            keys88: false,
            octave: 0,
            transpose: 0,
            velocity: 96,
            sustain: false,
            volume: 0.9,
            fx: TrackFx { reverb: 0.25, ..TrackFx::default() },
            master: MasterFx::default(),
            bpm: 120.0,
        }
    }
}

impl PianoSettings {
    /// Laagste noot van de letters ("1" = deze C).
    pub fn letter_base(&self) -> u8 {
        (LETTER_BASE as i32 + self.octave.clamp(-2, 2) as i32 * 12) as u8
    }

    /// Welke toetsen er op het scherm staan: (laagste, hoogste).
    pub fn range(&self) -> (u8, u8) {
        if self.keys88 {
            (21, 108)
        } else {
            let b = self.letter_base();
            (b, b + 60)
        }
    }

    /// Het geluid dat echt speelt: zonder SoundFont de ingebouwde piano.
    pub fn playable_sound(&self, bank: Option<&SoundBank>) -> Sound {
        match (&self.sound, bank) {
            (Sound::Font { bank: b, patch, .. }, Some(sb)) if sb.preset(*b, *patch).is_some() => self.sound.clone(),
            (Sound::Font { .. }, _) => Sound::Synth(Synth::Piano),
            (s, _) => s.clone(),
        }
    }
}

/// Is dit een zwarte toets?
pub fn is_black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

/// Noot bij een toets van het computertoetsenbord (`c` = kleine letter of cijfer).
pub fn char_note(c: char, shift: bool, base: u8) -> Option<u8> {
    let i = WHITE_KEYS.find(c.to_ascii_lowercase())?;
    let white = white_note(base, i);
    if !shift {
        return Some(white);
    }
    if i + 1 >= WHITE_KEYS.len() {
        return None;
    }
    // Shift = de zwarte toets rechts ervan (als die er is).
    let up = white + 1;
    (white < 127 && is_black(up)).then_some(up)
}

/// De `i`-de witte toets vanaf `base` (een C).
fn white_note(base: u8, i: usize) -> u8 {
    const STEPS: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
    (base as usize + (i / 7) * 12 + STEPS[i % 7] as usize).min(127) as u8
}

/// Wat er op een pianotoets staat (de computertoets), of None als er geen toets bij hoort.
pub fn key_label(note: u8, base: u8) -> Option<String> {
    let white = if is_black(note) { note.checked_sub(1)? } else { note };
    let i = (0..WHITE_KEYS.len()).find(|i| white_note(base, *i) == white)?;
    let c = WHITE_KEYS.as_bytes()[i] as char;
    if !is_black(note) {
        return Some(c.to_string());
    }
    Some(match c.to_digit(10) {
        Some(d) => SHIFTED_DIGITS.as_bytes()[d as usize] as char,
        None => c.to_ascii_uppercase(),
    }
    .to_string())
}

// ---------------------------------------------------------------------------------------------
// Opnemen en terugspelen
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PKind {
    On(u8, u8),
    Off(u8),
    Pedal(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PEvent {
    /// Seconden vanaf het begin van de opname.
    pub t: f64,
    pub kind: PKind,
}

/// Een opname.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Take {
    pub events: Vec<PEvent>,
    pub length: f64,
    pub sound: Option<Sound>,
}

impl Take {
    pub fn path() -> std::path::PathBuf {
        util::sub_dir("piano").join("opname.json")
    }

    pub fn load() -> Option<Self> {
        util::load_json(&Self::path())
    }

    pub fn save(&self) {
        let _ = util::save_json(&Self::path(), self);
    }

    pub fn notes(&self) -> usize {
        self.events.iter().filter(|e| matches!(e.kind, PKind::On(..))).count()
    }

    /// Welke noten klinken (ingedrukt) op tijd `t`.
    pub fn down_at(&self, t: f64) -> [bool; 128] {
        let mut down = [false; 128];
        for e in self.events.iter().take_while(|e| e.t <= t) {
            match e.kind {
                PKind::On(n, _) => down[n as usize & 0x7F] = true,
                PKind::Off(n) => down[n as usize & 0x7F] = false,
                PKind::Pedal(_) => {}
            }
        }
        down
    }

    /// Als MIDI-bestand (één spoor, met het juiste instrument en het pedaal).
    pub fn to_midi(&self, name: &str, bpm: f32) -> Vec<u8> {
        let kit = self.sound.as_ref().is_some_and(|s| s.is_drum());
        let ch: u8 = if kit { 9 } else { 0 };
        let mut tr = smf::SmfTrack::new(name);
        match &self.sound {
            Some(Sound::Font { bank, patch, .. }) if !kit => {
                tr.push(0, vec![0xB0, 0, (*bank).min(127) as u8]);
                tr.push(0, vec![0xC0, *patch & 0x7F]);
            }
            Some(Sound::Synth(s)) => tr.push(0, vec![0xC0, s.gm_program()]),
            _ => {}
        }
        for e in &self.events {
            let tick = smf::ticks(e.t, bpm);
            match e.kind {
                PKind::On(n, v) => tr.push(tick, vec![0x90 | ch, n & 0x7F, v.clamp(1, 127)]),
                PKind::Off(n) => tr.push(tick, vec![0x80 | ch, n & 0x7F, 0]),
                PKind::Pedal(d) => tr.push(tick, vec![0xB0 | ch, 64, if d { 127 } else { 0 }]),
            }
        }
        smf::write(&[tr], bpm, name)
    }
}

/// Neemt op wat er gespeeld wordt. De opname begint bij de eerste noot.
#[derive(Default)]
pub struct Recorder {
    start: Option<f64>,
    events: Vec<PEvent>,
    down: Vec<u8>,
    pedal: bool,
}

impl Recorder {
    pub fn push(&mut self, now: f64, kind: PKind) {
        if self.start.is_none() {
            if !matches!(kind, PKind::On(..)) {
                return;
            }
            self.start = Some(now);
            // Het pedaal was al ingedrukt: dat hoort bij de opname.
            if self.pedal {
                self.events.push(PEvent { t: 0.0, kind: PKind::Pedal(true) });
            }
        }
        match kind {
            PKind::On(n, _) => self.down.push(n),
            PKind::Off(n) => self.down.retain(|x| *x != n),
            PKind::Pedal(d) => self.pedal = d,
        }
        let t = now - self.start.unwrap_or(now);
        self.events.push(PEvent { t, kind });
    }

    pub fn set_pedal(&mut self, down: bool, now: f64) {
        if self.start.is_none() {
            self.pedal = down;
        } else {
            self.push(now, PKind::Pedal(down));
        }
    }

    pub fn started(&self) -> bool {
        self.start.is_some()
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        self.start.map(|s| now - s).unwrap_or(0.0)
    }

    /// Stoppen: losse noten en het pedaal netjes afsluiten.
    pub fn finish(mut self, now: f64, sound: Sound) -> Option<Take> {
        let start = self.start?;
        let t = now - start;
        for n in std::mem::take(&mut self.down) {
            self.events.push(PEvent { t, kind: PKind::Off(n) });
        }
        if self.pedal {
            self.events.push(PEvent { t, kind: PKind::Pedal(false) });
        }
        Some(Take { events: self.events, length: t, sound: Some(sound) })
    }
}

/// Terugspelen: plant de opname een klein stukje vooruit.
pub struct Player {
    /// Kloktijd waarop de opname begint.
    pub start: f64,
    next: usize,
}

impl Player {
    pub fn new(start: f64) -> Self {
        Self { start, next: 0 }
    }

    /// Alles tot `now + lookahead`: (kloktijd, gebeurtenis).
    pub fn tick(&mut self, take: &Take, now: f64, lookahead: f64) -> Vec<(f64, PKind)> {
        let mut out = Vec::new();
        while let Some(e) = take.events.get(self.next) {
            let at = self.start + e.t;
            if at > now + lookahead {
                break;
            }
            out.push((at, e.kind));
            self.next += 1;
        }
        out
    }

    pub fn done(&self, take: &Take, now: f64) -> bool {
        self.next >= take.events.len() && now > self.start + take.length + 0.05
    }
}

// ---------------------------------------------------------------------------------------------
// Geluid
// ---------------------------------------------------------------------------------------------

/// Kanaal van de live synthesizer (drumstellen op kanaal 10).
pub fn channel(sound: &Sound) -> u8 {
    if sound.is_drum() { 9 } else { 0 }
}

/// Bank en instrument kiezen, volume zetten.
pub fn setup_messages(sound: &Sound, volume: f32, sustain: bool) -> Vec<[u8; 3]> {
    let ch = channel(sound);
    let mut v = Vec::new();
    if let Sound::Font { bank, patch, .. } = sound {
        if *bank < 128 {
            v.push([0xB0 | ch, 0, *bank as u8]);
        }
        v.push([0xC0 | ch, *patch & 0x7F, 0]);
    }
    v.push([0xB0 | ch, 7, (volume.clamp(0.0, 1.2) / 1.2 * 127.0) as u8]);
    v.push([0xB0 | ch, 64, if sustain { 127 } else { 0 }]);
    v
}

/// Hoe lang een toets van een ingebouwd instrument maximaal doorklinkt (s).
pub const HOLD_GATE: f32 = 4.0;

/// Afspeelopties voor een vooraf berekende noot op de piano.
pub fn buffer_opts(note: u8, vel: u8, volume: f32) -> PlayOpts {
    let g = GROUP_KEYS.wrapping_add(note & 0x7F);
    let v = vel.clamp(1, 127) as f32 / 127.0;
    PlayOpts { gain: volume * (0.25 + 0.75 * v * v), choke: Some(g), bus: BUS_PIANO, ..PlayOpts::one_shot(255, 0, usize::MAX, g) }
}

/// Een opname offline mengen (WAV), met effecten.
pub fn render_take(take: &Take, s: &PianoSettings, bank: Option<&SoundBank>, cache: &NoteCache, rate: u32) -> Vec<f32> {
    let sound = take.sound.clone().unwrap_or_else(|| s.playable_sound(bank));
    let mut core = MixCore::new(rate);
    core.volume = 1.0;
    core.set_fx(BUS_PIANO, s.fx);
    core.set_master(s.master.params(s.bpm));
    let live = matches!(sound, Sound::Font { .. }) && bank.is_some();
    let frames_of = |t: f64| (t.max(0.0) * rate as f64).round() as u64;
    if live && let Some(sb) = bank {
        core.set_live(sb.live_synth(rate).map(Box::new));
        for m in setup_messages(&sound, s.volume, false) {
            core.midi(m);
        }
    }
    let ch = channel(&sound);
    let rel = sound.release_time().max(0.05);
    let mut pedal = false;
    let mut held_by_pedal: Vec<u8> = Vec::new();
    for e in &take.events {
        let at = frames_of(e.t);
        match e.kind {
            PKind::On(n, v) if live => core.schedule_due(at, OWNER_PIANO, Due::Midi([0x90 | ch, n, v])),
            PKind::Off(n) if live => core.schedule_due(at, OWNER_PIANO, Due::Midi([0x80 | ch, n, 0])),
            PKind::Pedal(d) if live => core.schedule_due(at, OWNER_PIANO, Due::Midi([0xB0 | ch, 64, if d { 127 } else { 0 }])),
            PKind::On(n, v) => {
                held_by_pedal.retain(|x| *x != n);
                if let Some(b) = cache.get(&sound, bank, rate, n, HOLD_GATE) {
                    core.schedule_due(at, OWNER_PIANO, Due::Play(buffer_opts(n, v, s.volume), Some(b as SongBuffer)));
                }
            }
            PKind::Off(n) => {
                if pedal {
                    held_by_pedal.push(n);
                } else {
                    core.schedule_due(at, OWNER_PIANO, Due::Release(GROUP_KEYS.wrapping_add(n), rel));
                }
            }
            PKind::Pedal(d) => {
                pedal = d;
                if !d {
                    for n in held_by_pedal.drain(..) {
                        core.schedule_due(at, OWNER_PIANO, Due::Release(GROUP_KEYS.wrapping_add(n), rel));
                    }
                }
            }
        }
    }
    let total = ((take.length + 4.0) * rate as f64) as usize;
    let mut out = Vec::with_capacity(total * 2);
    for _ in 0..total {
        let (l, r) = core.next_frame();
        out.push(l);
        out.push(r);
    }
    let min = (take.length * rate as f64) as usize * 2;
    while out.len() > min + 2 && out[out.len() - 1].abs() < 1e-4 && out[out.len() - 2].abs() < 1e-4 {
        out.pop();
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_follow_the_virtual_piano_layout() {
        let b = LETTER_BASE;
        assert_eq!(char_note('1', false, b), Some(36)); // C2
        assert_eq!(char_note('1', true, b), Some(37)); // C#2 = "!"
        assert_eq!(char_note('3', true, b), None); // E heeft geen kruis
        assert_eq!(char_note('8', false, b), Some(48)); // C3
        assert_eq!(char_note('t', false, b), Some(60)); // C4 (midden-C)
        assert_eq!(char_note('T', true, b), Some(61));
        assert_eq!(char_note('m', false, b), Some(96)); // C7
        assert_eq!(char_note('m', true, b), None);
        assert_eq!(char_note('-', false, b), None);
        assert_eq!(key_label(60, b).as_deref(), Some("t"));
        assert_eq!(key_label(61, b).as_deref(), Some("T"));
        assert_eq!(key_label(37, b).as_deref(), Some("!"));
        assert_eq!(key_label(49, b).as_deref(), Some("*"));
        assert_eq!(key_label(51, b).as_deref(), Some("("));
        assert_eq!(key_label(35, b), None);
        // Een octaaf hoger: "1" wordt C3.
        assert_eq!(char_note('1', false, b + 12), Some(48));
    }

    #[test]
    fn recording_starts_at_the_first_note_and_closes_hanging_notes() {
        let mut r = Recorder::default();
        r.set_pedal(true, 9.0);
        r.push(9.5, PKind::Off(10)); // voor de eerste noot: telt niet
        r.push(10.0, PKind::On(60, 100));
        r.push(10.5, PKind::On(64, 90));
        r.push(11.0, PKind::Off(60));
        let take = r.finish(12.0, Sound::Synth(Synth::Piano)).unwrap();
        assert_eq!(take.events[0].kind, PKind::Pedal(true));
        assert_eq!(take.events[1], PEvent { t: 0.0, kind: PKind::On(60, 100) });
        assert!((take.length - 2.0).abs() < 1e-9);
        assert!(take.events.iter().any(|e| e.kind == PKind::Off(64) && (e.t - 2.0).abs() < 1e-9));
        assert_eq!(take.events.last().unwrap().kind, PKind::Pedal(false));
        assert!(take.down_at(0.7)[64] && take.down_at(0.7)[60]);
        assert!(!take.down_at(1.2)[60]);
        assert_eq!(take.notes(), 2);
        assert!(Recorder::default().finish(1.0, Sound::Synth(Synth::Piano)).is_none());
    }

    #[test]
    fn playback_plans_ahead_in_order() {
        let take = Take {
            events: vec![PEvent { t: 0.0, kind: PKind::On(60, 100) }, PEvent { t: 0.5, kind: PKind::Off(60) }, PEvent { t: 1.0, kind: PKind::On(62, 100) }],
            length: 1.5,
            sound: None,
        };
        let mut p = Player::new(100.0);
        assert_eq!(p.tick(&take, 100.0, 0.1).len(), 1);
        assert_eq!(p.tick(&take, 100.45, 0.1), vec![(100.5, PKind::Off(60))]);
        assert_eq!(p.tick(&take, 100.95, 0.1).len(), 1);
        assert!(!p.done(&take, 101.2));
        assert!(p.done(&take, 101.6));
    }

    #[test]
    fn take_exports_to_midi_and_renders_with_builtin_piano() {
        let take = Take {
            events: vec![PEvent { t: 0.0, kind: PKind::On(60, 100) }, PEvent { t: 0.5, kind: PKind::Off(60) }],
            length: 0.5,
            sound: Some(Sound::Synth(Synth::Piano)),
        };
        let bytes = take.to_midi("Opname", 120.0);
        assert!(bytes.windows(3).any(|w| w == [0x90, 60, 100]));
        assert!(bytes.windows(2).any(|w| w == [0xC0, 0]));
        let s = PianoSettings::default();
        let rate = 8000;
        let mix = render_take(&take, &s, None, &NoteCache::default(), rate);
        assert!(mix.len() >= rate as usize, "{}", mix.len());
        assert!(mix[..rate as usize].iter().any(|x| x.abs() > 0.05));
    }

    /// Met een echte SoundFont: `PADPLAY_SF2=pad\naar.sf2 cargo test -- --ignored live`.
    #[test]
    #[ignore]
    fn live_soundfont_piano_plays_with_pedal() {
        let Ok(p) = std::env::var("PADPLAY_SF2") else { return };
        let bank = SoundBank::load(std::path::Path::new(&p)).unwrap();
        let take = Take {
            events: vec![
                PEvent { t: 0.0, kind: PKind::Pedal(true) },
                PEvent { t: 0.0, kind: PKind::On(60, 100) },
                PEvent { t: 0.2, kind: PKind::Off(60) },
                PEvent { t: 1.5, kind: PKind::Pedal(false) },
            ],
            length: 1.5,
            sound: Some(Sound::Font { bank: 0, patch: 0, name: "Piano".into() }),
        };
        let s = PianoSettings { fx: TrackFx::default(), ..PianoSettings::default() };
        let rate = 44100;
        let mix = render_take(&take, &s, Some(&bank), &NoteCache::default(), rate);
        let peak = |a: f64, b: f64| mix[(a * rate as f64) as usize * 2..(b * rate as f64) as usize * 2].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak(0.0, 0.2) > 0.05, "piano klinkt: {}", peak(0.0, 0.2));
        // Pedaal: na het loslaten (0,2 s) klinkt hij nog door.
        assert!(peak(1.0, 1.4) > 0.005, "pedaal houdt vast: {}", peak(1.0, 1.4));
        assert!(peak(1.0, 1.4) < peak(0.0, 0.2));
    }

    #[test]
    fn settings_fall_back_to_builtin_piano_without_soundfont() {
        let s = PianoSettings::default();
        assert_eq!(s.playable_sound(None), Sound::Synth(Synth::Piano));
        assert_eq!(s.range(), (36, 96));
        let s88 = PianoSettings { keys88: true, ..s };
        assert_eq!(s88.range(), (21, 108));
    }
}
