//! Tabblad "Piano": een groot toetsenbord zoals op virtuele-pianosites. Spelen kan met het
//! computertoetsenbord (1 2 3 … q w e … met Shift voor de zwarte toetsen), de muis, een
//! MIDI-keyboard via USB of de Launchpad.

use super::theme::{self, icon};
use super::{App, Tab, fxview};
use crate::audio::engine::{Due, GROUP_KEYS, OWNER_PIANO};
use crate::audio::fx::{BUS_PIANO, MasterParams, TrackFx};
use crate::audio::instruments::{FontPreset, Sound, Synth};
use crate::device::keys::KeyMsg;
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::piano::{self, HOLD_GATE, Labels, PKind, Player, Recorder, Take};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;
use std::time::Duration;

/// Wie een toets ingedrukt houdt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Src {
    Key(egui::Key),
    Mouse,
    Midi,
    Pad(Pad),
}

#[derive(Clone, Copy, PartialEq)]
enum Pedal {
    Space,
    Midi,
}

/// Families van General MIDI (instrumentnummer / 8).
const FAMILIES: [&str; 16] = ["Piano", "Klokjes", "Orgel", "Gitaar", "Bas", "Strijkers", "Ensemble", "Koper", "Riet", "Fluit", "Synth-lead", "Synth-pad", "Effecten", "Wereld", "Slagwerk", "Geluiden"];

pub struct PianoState {
    /// Ingedrukte toetsen: (bron, toets, noot die klinkt).
    held: Vec<(Src, u8, u8)>,
    /// Ingebouwde klanken: losgelaten maar nog vastgehouden door het pedaal.
    sustained: Vec<u8>,
    pedal_space: bool,
    pedal_midi: bool,
    /// Wat de live synthesizer nu heeft: (SoundFont, klank, volume, pedaal).
    synth_for: Option<(usize, Sound, u32, bool)>,
    fx_sent: Option<TrackFx>,
    pub master_sent: Option<MasterParams>,
    rec: Option<Recorder>,
    take: Option<Take>,
    play: Option<Player>,
    /// Terugspelen met ingebouwde klanken: pedaal en de noten die het vasthoudt.
    play_pedal: bool,
    play_sustained: Vec<u8>,
    sf_search: String,
    /// Gekozen familie in de instrumentenlijst (16 = drumstellen).
    family: usize,
    prewarm_for: Option<Sound>,
    /// Launchpad: laagste noot linksonder.
    pad_base: u8,
}

impl Default for PianoState {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            sustained: Vec::new(),
            pedal_space: false,
            pedal_midi: false,
            synth_for: None,
            fx_sent: None,
            master_sent: None,
            rec: None,
            take: Take::load(),
            play: None,
            play_pedal: false,
            play_sustained: Vec::new(),
            sf_search: String::new(),
            family: 0,
            prewarm_for: None,
            pad_base: 48,
        }
    }
}

/// Computertoets → teken uit de pianoreeks (cijfers en letters).
fn key_char(k: egui::Key) -> Option<char> {
    use egui::Key::*;
    Some(match k {
        Num0 => '0',
        Num1 => '1',
        Num2 => '2',
        Num3 => '3',
        Num4 => '4',
        Num5 => '5',
        Num6 => '6',
        Num7 => '7',
        Num8 => '8',
        Num9 => '9',
        _ => {
            let name = k.name();
            let mut it = name.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => c.to_ascii_lowercase(),
                _ => return None,
            }
        }
    })
}

/// Afmetingen van het toetsenbord op het scherm.
struct Keys {
    lo: u8,
    hi: u8,
    rect: Rect,
    ww: f32,
    bh: f32,
}

impl Keys {
    fn new(lo: u8, hi: u8, rect: Rect) -> Self {
        let whites = (lo..=hi).filter(|n| !piano::is_black(*n)).count().max(1);
        Self { lo, hi, rect, ww: rect.width() / whites as f32, bh: rect.height() * 0.63 }
    }

    fn white_index(&self, n: u8) -> usize {
        (self.lo..n).filter(|x| !piano::is_black(*x)).count()
    }

    fn key_rect(&self, n: u8) -> Rect {
        let r = self.rect;
        if piano::is_black(n) {
            let cx = r.left() + self.white_index(n) as f32 * self.ww;
            let bw = self.ww * 0.62;
            Rect::from_min_size(Pos2::new(cx - bw / 2.0, r.top()), Vec2::new(bw, self.bh))
        } else {
            Rect::from_min_size(Pos2::new(r.left() + self.white_index(n) as f32 * self.ww, r.top()), Vec2::new(self.ww, r.height()))
        }
    }

    /// Welke toets onder de muis zit, en hoe ver naar onder (0 = boven, 1 = onder).
    fn hit(&self, p: Pos2) -> Option<(u8, f32)> {
        if !self.rect.contains(p) {
            return None;
        }
        let frac = |r: Rect| ((p.y - r.top()) / r.height()).clamp(0.0, 1.0);
        if let Some(n) = (self.lo..=self.hi).filter(|n| piano::is_black(*n)).find(|n| self.key_rect(*n).contains(p)) {
            return Some((n, frac(self.key_rect(n))));
        }
        (self.lo..=self.hi).filter(|n| !piano::is_black(*n)).find(|n| self.key_rect(*n).contains(p)).map(|n| (n, frac(self.key_rect(n))))
    }
}

impl App {
    // ---------- geluid ----------

    fn piano_pedal(&self) -> bool {
        self.cfg.piano.sustain || self.piano.pedal_space || self.piano.pedal_midi
    }

    fn piano_sound(&self) -> Sound {
        self.cfg.piano.playable_sound(self.beat.bank.as_deref())
    }

    /// Speelt de piano via de live SoundFont-synthesizer (anders vooraf berekende noten)?
    fn piano_live(&self) -> bool {
        matches!(self.piano_sound(), Sound::Font { .. })
    }

    /// Synthesizer, instrument, volume, pedaal en effecten bijwerken.
    fn piano_sync(&mut self) {
        let Some(a) = &self.game.audio else { return };
        let s = &self.cfg.piano;
        if self.piano.fx_sent != Some(s.fx) {
            a.set_fx(BUS_PIANO, s.fx);
            self.piano.fx_sent = Some(s.fx);
        }
        let sound = s.playable_sound(self.beat.bank.as_deref());
        match (&sound, &self.beat.bank) {
            (Sound::Font { .. }, Some(bank)) => {
                let ptr = Arc::as_ptr(bank) as usize;
                let want = (ptr, sound.clone(), s.volume.to_bits(), self.cfg.piano.sustain || self.piano.pedal_space || self.piano.pedal_midi);
                if self.piano.synth_for.as_ref() != Some(&want) {
                    let same_font = self.piano.synth_for.as_ref().is_some_and(|x| x.0 == ptr);
                    let same_sound = self.piano.synth_for.as_ref().is_some_and(|x| x.0 == ptr && x.1 == sound);
                    if !same_font {
                        a.set_live_synth(bank.live_synth(a.sample_rate).map(Box::new));
                    } else if !same_sound {
                        a.live_off();
                    }
                    for m in piano::setup_messages(&sound, s.volume, want.3) {
                        a.midi(m);
                    }
                    self.piano.synth_for = Some(want);
                }
            }
            _ => {
                if self.piano.synth_for.take().is_some() {
                    a.set_live_synth(None);
                }
                // Ingebouwde klank: de middelste noten alvast berekenen.
                if self.piano.prewarm_for.as_ref() != Some(&sound) {
                    let jobs = (48u8..=72).map(|n| (sound.clone(), n, HOLD_GATE)).collect();
                    self.beat.cache.prewarm(jobs, self.beat.bank.clone(), a.sample_rate);
                    self.piano.prewarm_for = Some(sound);
                }
            }
        }
    }

    fn piano_sound_on(&mut self, n: u8, vel: u8) {
        self.piano_sync();
        let sound = self.piano_sound();
        let Some(a) = &self.game.audio else { return };
        if self.piano_live() {
            a.midi([0x90 | piano::channel(&sound), n, vel.clamp(1, 127)]);
        } else {
            self.piano.sustained.retain(|x| *x != n);
            if let Some(buf) = self.beat.cache.get(&sound, self.beat.bank.as_deref(), a.sample_rate, n, HOLD_GATE) {
                a.play_buffer(buf, piano::buffer_opts(n, vel, self.cfg.piano.volume));
            }
        }
    }

    fn piano_sound_off(&mut self, n: u8) {
        let sound = self.piano_sound();
        let live = self.piano_live();
        let pedal = self.piano_pedal();
        let Some(a) = &self.game.audio else { return };
        if live {
            // Het pedaal doet de synthesizer zelf.
            a.midi([0x80 | piano::channel(&sound), n, 0]);
        } else if pedal {
            self.piano.sustained.push(n);
        } else {
            a.release(GROUP_KEYS.wrapping_add(n & 0x7F), sound.release_time().max(0.05));
        }
    }

    fn piano_note_on(&mut self, src: Src, key: u8, vel: u8, now: f64) {
        if self.piano.held.iter().any(|h| h.0 == src && h.1 == key) {
            return;
        }
        let played = (key as i32 + self.cfg.piano.transpose as i32).clamp(0, 127) as u8;
        self.piano.held.push((src, key, played));
        self.piano_sound_on(played, vel);
        if let Some(r) = &mut self.piano.rec {
            r.push(now, PKind::On(played, vel.clamp(1, 127)));
        }
    }

    fn piano_note_off(&mut self, src: Src, key: u8, now: f64) {
        let Some(i) = self.piano.held.iter().position(|h| h.0 == src && h.1 == key) else { return };
        let (_, _, played) = self.piano.held.remove(i);
        // Nog door iets anders ingedrukt (muis én toetsenbord): laten klinken.
        if self.piano.held.iter().any(|h| h.2 == played) {
            return;
        }
        self.piano_sound_off(played);
        if let Some(r) = &mut self.piano.rec {
            r.push(now, PKind::Off(played));
        }
    }

    /// Alles loslaten dat deze bron vasthoudt.
    fn piano_release_src(&mut self, src: Src, now: f64) {
        let keys: Vec<u8> = self.piano.held.iter().filter(|h| h.0 == src).map(|h| h.1).collect();
        for k in keys {
            self.piano_note_off(src, k, now);
        }
    }

    fn piano_set_pedal(&mut self, which: Pedal, down: bool, now: f64) {
        let before = self.piano_pedal();
        match which {
            Pedal::Space => self.piano.pedal_space = down,
            Pedal::Midi => self.piano.pedal_midi = down,
        }
        self.piano_pedal_changed(before, now);
    }

    fn piano_pedal_changed(&mut self, before: bool, now: f64) {
        let after = self.piano_pedal();
        if before == after {
            return;
        }
        if self.piano_live() {
            self.piano_sync();
        } else if !after {
            let held: Vec<u8> = self.piano.held.iter().map(|h| h.2).collect();
            let rel = self.piano_sound().release_time().max(0.05);
            let notes: Vec<u8> = self.piano.sustained.drain(..).filter(|n| !held.contains(n)).collect();
            if let Some(a) = &self.game.audio {
                for n in notes {
                    a.release(GROUP_KEYS.wrapping_add(n & 0x7F), rel);
                }
            }
        }
        if let Some(r) = &mut self.piano.rec {
            r.set_pedal(after, now);
        }
    }

    /// Alles los (bij wisselen van tabblad).
    pub(super) fn piano_release_all(&mut self, now: f64) {
        let srcs: Vec<Src> = self.piano.held.iter().map(|h| h.0).filter(|s| *s != Src::Midi).collect();
        for s in srcs {
            self.piano_release_src(s, now);
        }
        if self.piano.pedal_space {
            self.piano_set_pedal(Pedal::Space, false, now);
        }
    }

    // ---------- elke frame ----------

    pub(super) fn piano_tick(&mut self, now: f64) {
        // Echo en galm zijn gedeeld: de piano of de beat bepaalt ze, afhankelijk van het tabblad.
        let master = if self.tab == Tab::Piano { self.cfg.piano.master.params(self.cfg.piano.bpm) } else { self.beat.proj.fx.params(self.beat.proj.bpm) };
        if self.piano.master_sent != Some(master)
            && let Some(a) = &self.game.audio
        {
            a.set_master_fx(master);
            self.piano.master_sent = Some(master);
        }
        if self.tab == Tab::Piano || self.piano.synth_for.is_some() || !self.piano.held.is_empty() {
            self.piano_sync();
        }
        self.piano_playback(now);
    }

    fn piano_playback(&mut self, now: f64) {
        let (Some(p), Some(take)) = (&mut self.piano.play, &self.piano.take) else { return };
        let events = p.tick(take, now, 0.12);
        let done = p.done(take, now);
        if !events.is_empty() {
            let sound = self.cfg.piano.playable_sound(self.beat.bank.as_deref());
            let live = matches!(sound, Sound::Font { .. });
            let ch = piano::channel(&sound);
            let rel = sound.release_time().max(0.05);
            let vol = self.cfg.piano.volume;
            if let Some(a) = &self.game.audio {
                for (at, kind) in events {
                    let when = self.clock + Duration::from_secs_f64(at.max(0.0));
                    match kind {
                        PKind::On(n, v) if live => a.at(when, OWNER_PIANO, Due::Midi([0x90 | ch, n, v])),
                        PKind::Off(n) if live => a.at(when, OWNER_PIANO, Due::Midi([0x80 | ch, n, 0])),
                        PKind::Pedal(d) if live => a.at(when, OWNER_PIANO, Due::Midi([0xB0 | ch, 64, if d { 127 } else { 0 }])),
                        PKind::On(n, v) => {
                            self.piano.play_sustained.retain(|x| *x != n);
                            if let Some(b) = self.beat.cache.get(&sound, self.beat.bank.as_deref(), a.sample_rate, n, HOLD_GATE) {
                                a.at(when, OWNER_PIANO, Due::Play(piano::buffer_opts(n, v, vol), Some(b)));
                            }
                        }
                        PKind::Off(n) => {
                            if self.piano.play_pedal {
                                self.piano.play_sustained.push(n);
                            } else {
                                a.at(when, OWNER_PIANO, Due::Release(GROUP_KEYS.wrapping_add(n), rel));
                            }
                        }
                        PKind::Pedal(d) => {
                            self.piano.play_pedal = d;
                            if !d {
                                for n in self.piano.play_sustained.drain(..) {
                                    a.at(when, OWNER_PIANO, Due::Release(GROUP_KEYS.wrapping_add(n), rel));
                                }
                            }
                        }
                    }
                }
            }
        }
        if done {
            self.piano.play = None;
            self.piano.play_pedal = false;
            self.piano.play_sustained.clear();
        }
    }

    fn piano_toggle_play(&mut self, now: f64) {
        if self.piano.play.is_some() {
            self.piano.play = None;
            self.piano.play_pedal = false;
            self.piano.play_sustained.clear();
            // Alles van de opname stil (niet wat je zelf nog vasthoudt).
            let mine: Vec<u8> = self.piano.held.iter().map(|h| h.2).collect();
            let mut notes: Vec<u8> =
                self.piano.take.iter().flat_map(|t| t.events.iter()).filter_map(|e| if let PKind::On(n, _) = e.kind { Some(n) } else { None }).filter(|n| !mine.contains(n)).collect();
            notes.sort_unstable();
            notes.dedup();
            let live = self.piano_live();
            let ch = piano::channel(&self.piano_sound());
            let pedal = self.piano_pedal();
            if let Some(a) = &self.game.audio {
                a.cancel_owner(OWNER_PIANO);
                for n in notes {
                    if live {
                        a.midi([0x80 | ch, n, 0]);
                    } else {
                        a.release(GROUP_KEYS.wrapping_add(n), 0.15);
                    }
                }
                if live {
                    // Het pedaal van de opname loslaten (tenzij je het zelf indrukt).
                    a.midi([0xB0 | ch, 64, if pedal { 127 } else { 0 }]);
                }
            }
        } else if self.piano.take.as_ref().is_some_and(|t| !t.events.is_empty()) {
            if self.piano.rec.is_some() {
                self.piano_toggle_record(now);
            }
            self.piano_sync();
            self.piano.play = Some(Player::new(now + 0.05));
        }
    }

    fn piano_toggle_record(&mut self, now: f64) {
        match self.piano.rec.take() {
            Some(r) => match r.finish(now, self.piano_sound()) {
                Some(take) => {
                    let n = take.notes();
                    take.save();
                    self.piano.take = Some(take);
                    self.toast_good(format!("Opname bewaard · {n} noten"));
                }
                None => self.toast_info("Niets opgenomen"),
            },
            None => {
                if self.piano.play.is_some() {
                    self.piano_toggle_play(now);
                }
                let mut r = Recorder::default();
                r.set_pedal(self.piano_pedal(), now);
                self.piano.rec = Some(r);
            }
        }
    }

    /// De opname met het instrument dat nu gekozen is.
    fn piano_take_for_export(&self) -> Option<Take> {
        let mut t = self.piano.take.clone()?;
        t.sound = Some(self.piano_sound());
        Some(t)
    }

    fn piano_export_midi(&mut self) {
        let Some(take) = self.piano_take_for_export() else { return };
        let Some(path) = rfd::FileDialog::new().set_title("Opname bewaren als MIDI").set_file_name("Piano-opname.mid").add_filter("MIDI", &["mid"]).save_file() else { return };
        match std::fs::write(&path, take.to_midi("Piano", self.cfg.piano.bpm)) {
            Ok(()) => self.toast_good("MIDI-bestand bewaard"),
            Err(e) => self.toast_bad(format!("Bewaren mislukt: {e}")),
        }
    }

    fn piano_export_wav(&mut self) {
        let Some(take) = self.piano_take_for_export() else { return };
        let Some(path) = rfd::FileDialog::new().set_title("Opname bewaren als WAV").set_file_name("Piano-opname.wav").add_filter("WAV", &["wav"]).save_file() else { return };
        let (s, bank, cache, rate) = (self.cfg.piano.clone(), self.beat.bank.clone(), self.beat.cache.clone(), self.game.audio_rate());
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mix = piano::render_take(&take, &s, bank.as_deref(), &cache, rate);
            let r = crate::audio::engine::write_wav(&path, rate, &mix).map(|_| path).map_err(|e| e.to_string());
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.wav_job = Some(rx);
        self.toast_info("Opname wordt gemengd…");
    }

    // ---------- invoer ----------

    /// Computertoetsenbord: 1 2 3 … q w e … (Shift = zwarte toets), spatie = pedaal.
    pub(super) fn piano_keyboard(&mut self, events: &[egui::Event], now: f64) {
        for e in events {
            let egui::Event::Key { key, physical_key, pressed, repeat, modifiers, .. } = e else { continue };
            // De plek op het toetsenbord telt, niet het teken (Shift+1 is "!", maar wel toets 1).
            let k = physical_key.unwrap_or(*key);
            if *repeat || modifiers.command || modifiers.alt {
                continue;
            }
            match k {
                egui::Key::Space => self.piano_set_pedal(Pedal::Space, *pressed, now),
                egui::Key::ArrowUp | egui::Key::ArrowDown if *pressed => {
                    let by = if k == egui::Key::ArrowUp { 1 } else { -1 };
                    self.cfg.piano.octave = (self.cfg.piano.octave + by).clamp(-2, 2);
                }
                egui::Key::ArrowLeft | egui::Key::ArrowRight if *pressed => {
                    let by = if k == egui::Key::ArrowRight { 1 } else { -1 };
                    self.cfg.piano.transpose = (self.cfg.piano.transpose + by).clamp(-12, 12);
                }
                _ if *pressed => {
                    let Some(c) = key_char(k) else { continue };
                    let Some(note) = piano::char_note(c, modifiers.shift, self.cfg.piano.letter_base()) else { continue };
                    let vel = self.cfg.piano.velocity;
                    self.piano_note_on(Src::Key(k), note, vel, now);
                }
                _ => self.piano_release_src(Src::Key(k), now),
            }
        }
    }

    /// Een MIDI-keyboard (op elk tabblad behalve "Beat maken").
    pub(super) fn piano_midi(&mut self, m: KeyMsg, now: f64) {
        match m {
            KeyMsg::NoteOn { note, vel } => self.piano_note_on(Src::Midi, note, vel, now),
            KeyMsg::NoteOff { note } => self.piano_note_off(Src::Midi, note, now),
            KeyMsg::Sustain(d) => self.piano_set_pedal(Pedal::Midi, d, now),
            KeyMsg::Raw(r) => {
                if self.piano_live()
                    && let Some(a) = &self.game.audio
                {
                    a.midi([r[0] | piano::channel(&self.piano_sound()), r[1], r[2]]);
                }
            }
        }
    }

    // ---------- Launchpad ----------

    fn pad_note(&self, p: Pad) -> Option<u8> {
        let (col, row_top) = p.grid_pos()?;
        let row = 7 - row_top;
        let n = self.piano.pad_base as i32 + col as i32 + row as i32 * 5;
        (0..128).contains(&n).then_some(n as u8)
    }

    pub(super) fn piano_event(&mut self, ev: PadEvent, now: f64) {
        if let Some(i) = ev.pad.top_index() {
            if !ev.pressed {
                return;
            }
            match i {
                0 => self.piano.pad_base = self.piano.pad_base.saturating_sub(12).max(12),
                1 => self.piano.pad_base = (self.piano.pad_base + 12).min(84),
                2 => {
                    let before = self.piano_pedal();
                    self.cfg.piano.sustain = !self.cfg.piano.sustain;
                    self.piano_pedal_changed(before, now);
                }
                3 => self.piano_toggle_record(now),
                4 => self.piano_toggle_play(now),
                _ => {}
            }
            return;
        }
        let Some(note) = self.pad_note(ev.pad) else { return };
        if ev.pressed {
            let vel = if ev.velocity >= 127 { self.cfg.piano.velocity } else { ev.velocity.max(20) };
            self.piano_note_on(Src::Pad(ev.pad), note, vel, now);
        } else {
            self.piano_release_src(Src::Pad(ev.pad), now);
        }
    }

    /// Welke toetsen nu ingedrukt zijn: (door jou, toets), (door de opname, noot die klinkt).
    fn piano_down(&self, now: f64) -> ([bool; 128], [bool; 128]) {
        let mut mine = [false; 128];
        for h in &self.piano.held {
            mine[h.1 as usize & 0x7F] = true;
        }
        let playback = match (&self.piano.play, &self.piano.take) {
            (Some(p), Some(t)) => t.down_at(now - p.start),
            _ => [false; 128],
        };
        (mine, playback)
    }

    pub(super) fn piano_frame(&self, now: f64) -> Frame {
        let mut f = Frame::default();
        let (mine, playback) = self.piano_down(now);
        let accent = Rgb::new(52, 211, 153);
        let blue = Rgb::new(70, 140, 255);
        for p in Pad::all_grid() {
            let Some(n) = self.pad_note(p) else { continue };
            let played = (n as i32 + self.cfg.piano.transpose as i32).clamp(0, 127) as usize;
            let c = if mine[n as usize] {
                accent
            } else if playback[played] {
                blue
            } else if n % 12 == 0 {
                Rgb::new(20, 80, 60)
            } else if piano::is_black(n) {
                Rgb::new(6, 6, 8)
            } else {
                Rgb::new(42, 42, 46)
            };
            f.set(p, c);
        }
        let white = Rgb::new(70, 70, 76);
        f.set(Pad::top(0), white);
        f.set(Pad::top(1), white);
        f.set(Pad::top(2), if self.piano_pedal() { Rgb::new(255, 170, 40) } else { Rgb::new(50, 34, 8) });
        let rec_on = self.piano.rec.is_some() && (now * 3.0).fract() < 0.6;
        f.set(Pad::top(3), if rec_on { Rgb::new(255, 30, 60) } else { Rgb::new(60, 6, 12) });
        f.set(
            Pad::top(4),
            if self.piano.play.is_some() {
                accent
            } else if self.piano.take.is_some() {
                Rgb::new(14, 60, 44)
            } else {
                Rgb::BLACK
            },
        );
        f
    }

    // ---------- tekenen ----------

    pub(super) fn piano_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let has_take = self.piano.take.as_ref().is_some_and(|t| !t.events.is_empty());
        theme::page_header(ui, "Piano", "Speel met je toetsenbord, de muis, een MIDI-keyboard of de Launchpad", |ui| {
            ui.add_enabled_ui(has_take, |ui| {
                if theme::button(ui, icon::EXPORT, "WAV").on_hover_text("Bewaar de opname als geluidsbestand").clicked() {
                    self.piano_export_wav();
                }
                if theme::button(ui, icon::EXPORT, "MIDI").on_hover_text("Bewaar de opname als MIDI-bestand (voor FL Studio, Ableton, MuseScore…)").clicked() {
                    self.piano_export_midi();
                }
            });
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("piano_scroll").auto_shrink([false, false]).show(ui, |ui| {
            self.piano_controls(ui, now);
            ui.add_space(10.0);
            self.piano_keyboard_view(ui, now);
            ui.add_space(10.0);
            self.piano_transport(ui, now);
            ui.add_space(12.0);
            self.piano_instruments(ui);
            ui.add_space(12.0);
            theme::section(ui, "Effecten", |ui| {
                let mut fx = self.cfg.piano.fx;
                if fxview::track_fx(ui, &mut fx) {
                    self.cfg.piano.fx = fx;
                }
                ui.add_space(4.0);
                let mut m = self.cfg.piano.master;
                if fxview::master_fx(ui, &mut m) {
                    self.cfg.piano.master = m;
                }
            });
        });
    }

    fn piano_controls(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let s = self.cfg.piano.clone();
            ui.label(theme::strong(self.piano_sound().name()).size(15.0));
            ui.add_space(8.0);
            let r = theme::pill(ui, "Sustain", s.sustain || self.piano.pedal_space || self.piano.pedal_midi)
                .on_hover_text("Noten blijven klinken na loslaten. Vasthouden: spatie of het pedaal van je keyboard.");
            if r.clicked() {
                let before = self.piano_pedal();
                self.cfg.piano.sustain = !self.cfg.piano.sustain;
                self.piano_pedal_changed(before, now);
            }
            ui.add_space(6.0);
            ui.label(theme::dim("Octaaf"));
            let mut o = s.octave as i32;
            if ui.add(egui::DragValue::new(&mut o).range(-2..=2).speed(0.05)).on_hover_text("Waar de letters op de piano liggen (pijl omhoog/omlaag)").changed() {
                self.cfg.piano.octave = o as i8;
            }
            ui.label(theme::dim("Transponeren"));
            let mut t = s.transpose as i32;
            if ui
                .add(egui::DragValue::new(&mut t).range(-12..=12).speed(0.05).custom_formatter(|v, _| if v == 0.0 { "0".into() } else { format!("{v:+.0}") }))
                .on_hover_text("Alles een paar halve tonen hoger of lager (pijl links/rechts)")
                .changed()
            {
                self.cfg.piano.transpose = t as i8;
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let s = self.cfg.piano.clone();
            ui.label(theme::dim("Aanslag"));
            ui.spacing_mut().slider_width = 90.0;
            let mut v = s.velocity as f32;
            if ui.add(egui::Slider::new(&mut v, 20.0..=127.0).show_value(false)).on_hover_text("Hoe hard het toetsenbord en de muis spelen (een MIDI-keyboard voelt dat zelf)").changed() {
                self.cfg.piano.velocity = v as u8;
            }
            ui.label(theme::dim("Volume"));
            let mut vol = s.volume;
            if ui.add(egui::Slider::new(&mut vol, 0.0..=1.2).show_value(false)).changed() {
                self.cfg.piano.volume = vol;
            }
            ui.add_space(6.0);
            let names: Vec<&str> = Labels::ALL.iter().map(|l| l.name()).collect();
            let cur = Labels::ALL.iter().position(|l| *l == s.labels).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &names, cur, &["Computertoetsen op de piano", "Namen van de noten", "Niets op de toetsen"]) {
                self.cfg.piano.labels = Labels::ALL[i];
            }
            if let Some(i) = theme::segmented(ui, &["61", "88"], s.keys88 as usize, &["61 toetsen (zoals de letters)", "Een hele piano"]) {
                self.cfg.piano.keys88 = i == 1;
            }
        });
    }

    fn piano_keyboard_view(&mut self, ui: &mut egui::Ui, now: f64) {
        let s = self.cfg.piano.clone();
        let (lo, hi) = s.range();
        let w = ui.available_width();
        let h = (w * if s.keys88 { 0.13 } else { 0.19 }).clamp(150.0, 250.0);
        // Behuizing: donker, met een dun vilt-randje zoals een echte piano.
        let (outer, _) = ui.allocate_exact_size(Vec2::new(w, h + 26.0), Sense::hover());
        let painter = ui.painter_at(outer);
        painter.rect_filled(outer, CornerRadius::same(theme::CARD_RADIUS), theme::DEVICE());
        let felt = Rect::from_min_size(outer.min + Vec2::new(12.0, 12.0), Vec2::new(w - 24.0, 3.0));
        painter.rect_filled(felt, CornerRadius::same(1), theme::REC.gamma_multiply(0.75));
        let rect = Rect::from_min_size(outer.min + Vec2::new(12.0, 15.0), Vec2::new(w - 24.0, h));
        let keys = Keys::new(lo, hi, rect);
        let (mine, playback) = self.piano_down(now);
        let shift = |n: u8| (n as i32 + s.transpose as i32).clamp(0, 127) as usize;
        let base = s.letter_base();
        let label = |n: u8| -> Option<String> {
            match s.labels {
                Labels::Keys => piano::key_label(n, base),
                Labels::Notes => Some(if piano::is_black(n) { crate::beat::NOTE_NAMES[n as usize % 12].to_string() } else { crate::beat::note_name(n) }),
                Labels::None => None,
            }
        };
        let accent = theme::ACCENT();
        let blue = Color32::from_rgb(70, 140, 255);
        let font = egui::FontId::proportional((keys.ww * 0.42).clamp(9.0, 14.0));
        for n in (lo..=hi).filter(|n| !piano::is_black(*n)) {
            let r = keys.key_rect(n).shrink2(Vec2::new(0.5, 0.0));
            let down = mine[n as usize];
            let fill = if down {
                accent
            } else if playback[shift(n)] {
                blue
            } else {
                Color32::from_rgb(246, 246, 248)
            };
            painter.rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: 5, se: 5 }, fill);
            painter.rect_stroke(r, CornerRadius { nw: 0, ne: 0, sw: 5, se: 5 }, Stroke::new(1.0, Color32::from_rgb(170, 172, 180)), StrokeKind::Inside);
            if let Some(t) = label(n) {
                let col = if down { Color32::WHITE } else { Color32::from_rgb(110, 114, 124) };
                painter.text(Pos2::new(r.center().x, r.bottom() - 14.0), egui::Align2::CENTER_CENTER, t, font.clone(), col);
            }
            if n == 60 && s.labels != Labels::Notes {
                painter.circle_filled(Pos2::new(r.center().x, r.bottom() - 30.0), 2.5, Color32::from_rgb(190, 192, 200));
            }
        }
        for n in (lo..=hi).filter(|n| piano::is_black(*n)) {
            let r = keys.key_rect(n);
            let down = mine[n as usize];
            let fill = if down {
                accent
            } else if playback[shift(n)] {
                blue
            } else {
                Color32::from_rgb(28, 28, 32)
            };
            painter.rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, fill);
            if !down {
                // Lichte rand onderaan, alsof de toets iets omhoog staat.
                let lip = Rect::from_min_max(Pos2::new(r.left() + 2.0, r.bottom() - 6.0), Pos2::new(r.right() - 2.0, r.bottom() - 2.0));
                painter.rect_filled(lip, CornerRadius::same(2), Color32::from_rgb(58, 58, 64));
            }
            if let Some(t) = label(n) {
                let col = if down { Color32::WHITE } else { Color32::from_rgb(200, 202, 210) };
                painter.text(Pos2::new(r.center().x, r.bottom() - 16.0), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional((keys.ww * 0.36).clamp(8.0, 12.0)), col);
            }
        }
        // Muis: indrukken, en slepen over de toetsen (glissando). Lager op de toets = harder.
        let resp = ui.interact(rect, egui::Id::unique("piano_keys"), Sense::click_and_drag());
        let target = if resp.is_pointer_button_down_on() { ui.input(|i| i.pointer.interact_pos()).and_then(|p| keys.hit(p)) } else { None };
        let current = self.piano.held.iter().find(|h| h.0 == Src::Mouse).map(|h| h.1);
        if target.map(|t| t.0) != current {
            self.piano_release_src(Src::Mouse, now);
            if let Some((n, frac)) = target {
                let vel = (35.0 + 92.0 * frac).round() as u8;
                self.piano_note_on(Src::Mouse, n, vel, now);
            }
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    fn piano_transport(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let recording = self.piano.rec.is_some();
            if theme::record_button(ui, if recording { "Stop opname" } else { "Opnemen" }, recording, now).on_hover_text("De opname begint bij de eerste noot").clicked() {
                self.piano_toggle_record(now);
            }
            let has_take = self.piano.take.as_ref().is_some_and(|t| !t.events.is_empty());
            let playing = self.piano.play.is_some();
            ui.add_enabled_ui(has_take || playing, |ui| {
                if theme::button(ui, if playing { icon::STOP } else { icon::PLAY }, if playing { "Stop" } else { "Afspelen" }).clicked() {
                    self.piano_toggle_play(now);
                }
            });
            let info = match (&self.piano.rec, &self.piano.take, &self.piano.play) {
                (Some(r), _, _) if r.started() => format!("Opnemen · {}", clock(r.elapsed(now))),
                (Some(_), _, _) => "Klaar om op te nemen · speel een noot".into(),
                (None, Some(t), Some(p)) => format!("{} / {}", clock((now - p.start).clamp(0.0, t.length)), clock(t.length)),
                (None, Some(t), None) if !t.events.is_empty() => format!("Opname: {} noten · {}", t.notes(), clock(t.length)),
                _ => "Nog geen opname".into(),
            };
            ui.label(theme::small_label(info));
            if has_take && !recording && !playing && theme::icon_button(ui, icon::DELETE, "Opname weggooien").clicked() {
                self.piano.take = None;
                let _ = std::fs::remove_file(Take::path());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut on = self.cfg.midi_keys;
                if theme::toggle(ui, &mut on).on_hover_text("MIDI-keyboards via USB vanzelf verbinden").changed() {
                    self.cfg.midi_keys = on;
                    self.midi_keys.set_enabled(on);
                }
                let names = &self.midi_names;
                let (col, text) = match (self.cfg.midi_keys, names.first()) {
                    (false, _) => (theme::FAINT(), "MIDI-keyboard uit".to_string()),
                    (true, Some(n)) if names.len() == 1 => (theme::GOOD, format!("MIDI: {n}")),
                    (true, Some(n)) => (theme::GOOD, format!("MIDI: {n} + {}", names.len() - 1)),
                    (true, None) => (theme::FAINT(), "Geen MIDI-keyboard · sluit er een aan via USB".to_string()),
                };
                theme::dot_label(ui, col, text);
            });
        });
        ui.add_space(2.0);
        ui.label(theme::small_label("Toetsen: 1 2 3 … q w e … m · Shift = zwarte toets · spatie = sustain · pijl omhoog/omlaag = octaaf · links/rechts = transponeren"));
    }

    fn piano_instruments(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::strong("Instrument").size(15.0));
                ui.add_space(10.0);
                let font_mode = matches!(self.cfg.piano.sound, Sound::Font { .. });
                if let Some(i) = theme::segmented(
                    ui,
                    &["SoundFont", "Ingebouwd"],
                    if font_mode { 0 } else { 1 },
                    &["Echte instrumenten uit GeneralUser GS (of je eigen .sf2)", "Ingebouwde synthesizers, werken altijd"],
                ) {
                    self.cfg.piano.sound = if i == 0 { Sound::Font { bank: 0, patch: 0, name: "Grand Piano".into() } } else { Sound::Synth(Synth::Piano) };
                }
                if font_mode && let Some(sb) = &self.beat.bank {
                    ui.add_space(10.0);
                    ui.add(egui::TextEdit::singleline(&mut self.piano.sf_search).hint_text("Zoeken: piano, viool, trompet…").desired_width(200.0));
                    ui.label(theme::small_label(format!("{} · {} instrumenten", sb.name, sb.presets.len())));
                }
            });
            ui.add_space(8.0);
            match self.cfg.piano.sound.clone() {
                Sound::Font { bank, patch, .. } => {
                    let Some(sb) = self.beat.bank.clone() else {
                        self.beat_font_missing(ui);
                        return;
                    };
                    let q = self.piano.sf_search.to_lowercase();
                    if q.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for (i, name) in FAMILIES.iter().enumerate().chain(std::iter::once((16, &"Drumstellen"))) {
                                if theme::pill(ui, name, self.piano.family == i).clicked() {
                                    self.piano.family = i;
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }
                    let fam = self.piano.family;
                    let fits = |p: &FontPreset| {
                        if !q.is_empty() {
                            p.name.to_lowercase().contains(&q)
                        } else if fam == 16 {
                            p.is_kit()
                        } else {
                            !p.is_kit() && (p.patch / 8) as usize == fam
                        }
                    };
                    let mut pick: Option<FontPreset> = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for p in sb.presets.iter().filter(|p| fits(p)) {
                            if theme::pill(ui, &p.name, p.bank == bank && p.patch == patch).clicked() {
                                pick = Some(p.clone());
                            }
                        }
                    });
                    if let Some(p) = pick {
                        self.cfg.piano.sound = Sound::Font { bank: p.bank, patch: p.patch, name: p.name };
                    }
                }
                Sound::Synth(cur) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for x in Synth::ALL {
                            if theme::pill(ui, x.name(), x == cur).clicked() {
                                self.cfg.piano.sound = Sound::Synth(x);
                            }
                        }
                    });
                }
                Sound::Drum { .. } => self.cfg.piano.sound = Sound::Synth(Synth::Piano),
            }
        });
    }
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
