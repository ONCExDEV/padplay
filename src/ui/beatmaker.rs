//! Tabblad "Beat maken": 8 sporen × 16 stappen, patronen A–H, instrumenten (ingebouwd of uit een
//! SoundFont), live inspelen en de Launchpad als drumcomputer en toetsenbord.

use super::fxview;
use super::theme::{self, icon};
use super::{App, pad_view};
use crate::audio::drums::DrumSound;
use crate::audio::engine::{GROUP_BEAT, GROUP_BEAT_HATS, GROUP_CLICK, GROUP_KEYS, PlayOpts, SLOT_CLICK};
use crate::audio::fx::TrackFx;
use crate::audio::instruments::{self as inst, NoteCache, SoundBank, Synth};
use crate::beat::pads::{BeatPads, PadAction, PadLook, PadView};
use crate::beat::{self, BeatProject, Hit, LOOKAHEAD, PATTERNS, STEPS, Scale, SeqOut, Sequencer, Sound, TRACKS};
use crate::config::Config;
use crate::device::keys::KeyMsg;
use crate::device::{Frame, PadEvent};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Hoe lang een live gespeelde noot maximaal doorklinkt (s); loslaten stopt hem eerder.
const LIVE_GATE: f32 = 4.0;

pub struct BeatState {
    pub proj: BeatProject,
    pub id: String,
    pub seq: Sequencer,
    pub pads: BeatPads,
    pub recording: bool,
    pub cache: NoteCache,
    pub bank: Option<Arc<SoundBank>>,
    bank_job: Option<Receiver<Result<SoundBank, String>>>,
    download_job: Option<Receiver<Result<PathBuf, String>>>,
    /// Wanneer elk spoor voor het laatst klonk (voor de lampjes).
    flash: [f64; TRACKS],
    dirty: bool,
    last_save: f64,
    undo: Vec<BeatProject>,
    redo: Vec<BeatProject>,
    /// Live ingespeelde noten die nog ingedrukt zijn: (spoor, noot, patroon, stap, begintijd).
    live: Vec<(usize, u8, usize, u8, f64)>,
    /// Pianorol: laagste noot ten opzichte van de grondtoon van het spoor.
    roll_offset: i32,
    /// Pianorol: voor welk spoor/patroon/klank het beginpunt berekend is, en dat beginpunt.
    roll_for: Option<(usize, usize, String)>,
    roll_anchor: i32,
    /// Lengte (stappen) van nieuwe noten in de pianorol.
    new_len: u8,
    /// Slepen over de stappen: aan- of uitzetten, en welke al geweest zijn.
    drag_paint: Option<bool>,
    painted: Vec<(usize, usize)>,
    pad_state: pad_view::PadState,
    sf_search: String,
    confirm_delete: bool,
    beats: Option<Vec<(String, String)>>,
    prewarm_due: bool,
    /// Computertoetsen die als pianotoets ingedrukt zijn.
    keys_down: Vec<(egui::Key, u8)>,
    taps: Vec<f64>,
    /// Effecten die de mixer al heeft (per spoor).
    fx_sent: [Option<TrackFx>; TRACKS],
    /// Effecten-kaart open.
    show_fx: bool,
}

impl BeatState {
    pub fn new(cfg: &Config) -> Self {
        let (proj, id) = cfg.beat_last.as_ref().and_then(|id| BeatProject::load(id).map(|p| (p, id.clone()))).unwrap_or_else(|| (BeatProject::new("Mijn beat"), BeatProject::new_id()));
        Self {
            proj,
            id,
            seq: Sequencer::default(),
            pads: BeatPads::default(),
            recording: false,
            cache: NoteCache::default(),
            bank: None,
            bank_job: None,
            download_job: None,
            flash: [-10.0; TRACKS],
            dirty: false,
            last_save: 0.0,
            undo: Vec::new(),
            redo: Vec::new(),
            live: Vec::new(),
            roll_offset: 0,
            roll_for: None,
            roll_anchor: 48,
            new_len: 1,
            drag_paint: None,
            painted: Vec::new(),
            pad_state: pad_view::PadState::default(),
            sf_search: String::new(),
            confirm_delete: false,
            beats: None,
            prewarm_due: true,
            keys_down: Vec::new(),
            taps: Vec::new(),
            fx_sent: [None; TRACKS],
            show_fx: false,
        }
    }

    fn look(&self, now: f64) -> PadLook {
        let mut flash = [0.0f32; TRACKS];
        for (t, f) in self.flash.iter().enumerate() {
            if now >= *f {
                flash[t] = (1.0 - (now - f) / 0.16).clamp(0.0, 1.0) as f32;
            }
        }
        PadLook { now, playing: self.seq.playing, recording: self.recording, pos: self.seq.position(now), flash }
    }
}

/// Kleur van een spoor op het scherm.
fn track_color(t: &beat::Track) -> Color32 {
    theme::led(t.color)
}

/// Computertoetsenbord als piano: A W S E D F T G Y H U J K O L P (vanaf C).
fn piano_key(k: egui::Key) -> Option<u8> {
    use egui::Key::*;
    Some(match k {
        A => 0,
        W => 1,
        S => 2,
        E => 3,
        D => 4,
        F => 5,
        T => 6,
        G => 7,
        Y => 8,
        H => 9,
        U => 10,
        J => 11,
        K => 12,
        O => 13,
        L => 14,
        P => 15,
        _ => return None,
    })
}

impl App {
    // ---------- SoundFont ----------

    /// Bij het starten: de gekozen SoundFont (of een eerder gedownloade GeneralUser GS) laden.
    pub(super) fn beat_init(&mut self) {
        let path = self.cfg.soundfont.clone().filter(|p| p.is_file()).or_else(|| Some(inst::generaluser_path()).filter(|p| p.is_file()));
        if let Some(p) = path {
            self.beat_load_bank(p);
        }
    }

    fn beat_load_bank(&mut self, path: PathBuf) {
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(SoundBank::load(&path).map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
        self.beat.bank_job = Some(rx);
    }

    fn beat_download(&mut self) {
        if self.beat.download_job.is_some() {
            return;
        }
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(inst::download_generaluser().map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
        self.beat.download_job = Some(rx);
        self.toast_info("GeneralUser GS wordt gedownload (± 32 MB)…");
    }

    fn beat_poll(&mut self) {
        if let Some(rx) = &self.beat.download_job
            && let Ok(r) = rx.try_recv()
        {
            self.beat.download_job = None;
            match r {
                Ok(p) => self.beat_load_bank(p),
                Err(e) => self.toast_bad(format!("Downloaden lukte niet: {e}")),
            }
        }
        if let Some(rx) = &self.beat.bank_job
            && let Ok(r) = rx.try_recv()
        {
            self.beat.bank_job = None;
            match r {
                Ok(b) => {
                    let n = b.presets.len();
                    let name = b.name.clone();
                    self.cfg.soundfont = Some(b.path.clone());
                    self.beat.bank = Some(Arc::new(b));
                    self.beat.cache.clear();
                    self.beat.prewarm_due = true;
                    self.toast_good(format!("{name} geladen · {n} instrumenten"));
                }
                Err(e) => self.toast_bad(format!("SoundFont laden lukte niet: {e}")),
            }
        }
    }

    // ---------- elke frame ----------

    pub(super) fn beat_tick(&mut self, now: f64) {
        self.beat_poll();
        let rate = self.game.audio_rate();
        if std::mem::take(&mut self.beat.prewarm_due) {
            self.beat.cache.prewarm(self.beat.proj.render_jobs(), self.beat.bank.clone(), rate);
        }
        // Effecten per spoor naar de mixer (alleen wat veranderd is).
        if let Some(a) = &self.game.audio {
            for (t, tr) in self.beat.proj.tracks.iter().enumerate().take(TRACKS) {
                if self.beat.fx_sent[t] != Some(tr.fx) {
                    a.set_fx(beat::bus(t), tr.fx);
                    self.beat.fx_sent[t] = Some(tr.fx);
                }
            }
        }
        let look = self.beat.look(now);
        self.beat.pads.follow_playhead(look.pos);
        let outs = self.beat.seq.tick(&self.beat.proj, now, LOOKAHEAD);
        if !outs.is_empty() {
            let sl = self.beat.seq.current_step_len() as f32;
            for o in outs {
                let when = self.clock + Duration::from_secs_f64(o_time(&o).max(0.0));
                match o {
                    SeqOut::Note { time, track, hit, .. } => {
                        self.beat.flash[track] = time;
                        let sound = &self.beat.proj.tracks[track].sound;
                        let Some(buf) = self.beat.cache.get(sound, self.beat.bank.as_deref(), rate, hit.note, beat::gate(&hit, sl)) else { continue };
                        if let Some(a) = &self.game.audio {
                            a.play_at(when, beat::play_opts(&self.beat.proj, track, hit.accent), Some(buf));
                        }
                    }
                    SeqOut::Click { accent, .. } => {
                        if let Some(a) = &self.game.audio {
                            let len = a.sample_rate as usize / 20;
                            let (s, e) = if accent { (0, len) } else { (len, 2 * len) };
                            a.play_at(when, PlayOpts { gain: 0.5, ..PlayOpts::one_shot(SLOT_CLICK, s, e, GROUP_CLICK) }, None);
                        }
                    }
                }
            }
        }
        // Bewaren (niet tijdens slepen).
        if self.beat.dirty && now - self.beat.last_save > 1.0 && !self.ctx.input(|i| i.pointer.any_down()) {
            self.beat_save(now);
        }
    }

    fn beat_save(&mut self, now: f64) {
        self.beat.proj.save(&self.beat.id);
        self.cfg.beat_last = Some(self.beat.id.clone());
        self.beat.dirty = false;
        self.beat.last_save = now;
        self.beat.beats = None;
    }

    /// Wat de Launchpad laat zien als "Beat maken" open is.
    pub(super) fn beat_frame(&self, now: f64) -> Frame {
        self.beat.pads.render(&self.beat.proj, &self.beat.look(now))
    }

    /// Een aanpassing met ongedaan maken.
    fn beat_edit(&mut self, f: impl FnOnce(&mut BeatProject)) {
        let before = self.beat.proj.clone();
        f(&mut self.beat.proj);
        if self.beat.proj != before {
            self.beat.undo.push(before);
            if self.beat.undo.len() > 80 {
                self.beat.undo.remove(0);
            }
            self.beat.redo.clear();
            self.beat.dirty = true;
            self.beat.prewarm_due = true;
        }
    }

    pub(super) fn beat_undo(&mut self) {
        if let Some(p) = self.beat.undo.pop() {
            self.beat.redo.push(std::mem::replace(&mut self.beat.proj, p));
            self.beat.dirty = true;
        }
    }

    pub(super) fn beat_redo(&mut self) {
        if let Some(p) = self.beat.redo.pop() {
            self.beat.undo.push(std::mem::replace(&mut self.beat.proj, p));
            self.beat.dirty = true;
        }
    }

    pub(super) fn beat_toggle_play(&mut self, now: f64) {
        if self.beat.seq.playing {
            self.beat.seq.stop();
            if let Some(a) = &self.game.audio {
                a.cancel_scheduled();
                for t in 0..TRACKS as u8 {
                    a.release(GROUP_BEAT + t, 0.04);
                }
                a.release(GROUP_BEAT_HATS, 0.04);
            }
        } else {
            // Het liedje stoppen, anders klinkt alles door elkaar.
            self.game.stop();
            self.beat.prewarm_due = true;
            self.beat.seq.start(&self.beat.proj, now);
        }
    }

    /// Alle ingedrukte toetsen loslaten (bij wisselen van tabblad).
    pub(super) fn beat_release_all(&mut self, now: f64) {
        for a in self.beat.pads.release_all() {
            self.beat_action(a, now);
        }
        let keys: Vec<u8> = self.beat.keys_down.drain(..).map(|k| k.1).collect();
        let t = self.beat.pads.track;
        for n in keys {
            self.beat_note_off(t, n, now);
        }
    }

    /// Een knop van de Launchpad (of de muis op de Launchpad op het scherm).
    pub(super) fn beat_event(&mut self, ev: PadEvent, now: f64) {
        let actions = self.beat.pads.handle(ev, &self.beat.proj);
        for a in actions {
            self.beat_action(a, now);
        }
    }

    fn beat_action(&mut self, a: PadAction, now: f64) {
        let p = self.beat.proj.current;
        match a {
            PadAction::TogglePlay => self.beat_toggle_play(now),
            PadAction::ToggleRecord => self.beat_toggle_record(now),
            PadAction::ToggleMetronome => {
                self.beat.proj.metronome = !self.beat.proj.metronome;
                self.beat.dirty = true;
            }
            PadAction::ToggleStep { track, step } => {
                let mut on = false;
                self.beat_edit(|b| on = b.toggle_step(p, track, step));
                if on && !self.beat.seq.playing {
                    let note = self.beat.proj.tracks[track].pad_note(self.beat.proj.root);
                    self.beat_preview(track, note, 0.25, now);
                }
            }
            PadAction::ToggleMute(t) => {
                if let Some(tr) = self.beat.proj.tracks.get_mut(t) {
                    tr.mute = !tr.mute;
                    self.beat.dirty = true;
                }
            }
            PadAction::SelectPattern(i) => {
                if i < PATTERNS {
                    self.beat.proj.current = i;
                    self.beat.dirty = true;
                }
            }
            PadAction::NoteOn { track, note, vel } => self.beat_note_on(track, note, vel, now),
            PadAction::NoteOff { track, note } => self.beat_note_off(track, note, now),
        }
    }

    fn beat_toggle_record(&mut self, now: f64) {
        self.beat.recording = !self.beat.recording;
        if self.beat.recording && !self.beat.seq.playing {
            self.beat_toggle_play(now);
        }
    }

    /// Een noot meteen laten klinken, en tijdens opnemen in het patroon zetten.
    fn beat_note_on(&mut self, track: usize, note: u8, vel: f32, now: f64) {
        let Some(tr) = self.beat.proj.tracks.get(track).cloned() else { return };
        let rate = self.game.audio_rate();
        let drum = tr.sound.release_time() <= 0.0;
        let gate = if drum { 0.5 } else { LIVE_GATE };
        if let Some(buf) = self.beat.cache.get(&tr.sound, self.beat.bank.as_deref(), rate, note, gate) {
            let mut o = beat::play_opts(&self.beat.proj, track, false);
            o.gain = tr.volume * (0.5 + 0.5 * vel);
            if !drum {
                let g = GROUP_KEYS.wrapping_add(note & 0x7F);
                o.group = g;
                o.choke = Some(g);
            }
            if let Some(a) = &self.game.audio {
                a.play_buffer(buf, o);
            }
        } else if tr.sound.needs_font() {
            self.toast_info("Dit spoor gebruikt een SoundFont · download of kies er eerst een");
        }
        self.beat.flash[track] = now;
        if self.beat.recording && self.beat.seq.playing {
            let lat = self.game.audio.as_ref().map(|a| a.output_latency()).unwrap_or(0.0);
            if let Some((p, step)) = self.beat.seq.quantize(&self.beat.proj, now - lat) {
                let hit = Hit { step: step as u8, note, len: 1, accent: vel > 0.85 };
                self.beat_edit(|b| b.put_hit(p, track, hit));
                self.beat.live.push((track, note, p, step as u8, now));
            }
        }
    }

    fn beat_note_off(&mut self, track: usize, note: u8, now: f64) {
        let rel = self.beat.proj.tracks.get(track).map(|t| t.sound.release_time()).unwrap_or(0.0);
        if rel > 0.0
            && let Some(a) = &self.game.audio
        {
            a.release(GROUP_KEYS.wrapping_add(note & 0x7F), rel);
        }
        if let Some(i) = self.beat.live.iter().position(|l| l.0 == track && l.1 == note) {
            let (t, n, p, step, t0) = self.beat.live.remove(i);
            let len = ((now - t0) / self.beat.seq.current_step_len()).round().clamp(1.0, STEPS as f64) as u8;
            if len > 1 && self.beat.proj.tracks[t].sound.pitched() && !self.beat.proj.tracks[t].sound.is_drum() {
                self.beat.proj.set_len(p, t, step, n, len);
                self.beat.dirty = true;
            }
        }
    }

    /// Kort laten horen (stap aangezet, noot in de pianorol).
    fn beat_preview(&mut self, track: usize, note: u8, secs: f32, now: f64) {
        let Some(tr) = self.beat.proj.tracks.get(track) else { return };
        let rate = self.game.audio_rate();
        if let Some(buf) = self.beat.cache.get(&tr.sound, self.beat.bank.as_deref(), rate, note, secs)
            && let Some(a) = &self.game.audio
        {
            a.play_buffer(buf, beat::play_opts(&self.beat.proj, track, false));
        }
        self.beat.flash[track] = now;
    }

    /// Toetsen in "Beat maken": spatie = start/stop, letters = piano op het gekozen spoor.
    pub(super) fn beat_keyboard(&mut self, events: &[egui::Event], now: f64) {
        for e in events {
            let egui::Event::Key { key, pressed, repeat, modifiers, .. } = e else { continue };
            if *repeat || modifiers.command || modifiers.alt {
                continue;
            }
            match key {
                egui::Key::Space if *pressed => self.beat_toggle_play(now),
                egui::Key::Z if *pressed => self.beat_shift_octave(-1),
                egui::Key::X if *pressed => self.beat_shift_octave(1),
                k => {
                    let Some(off) = piano_key(*k) else { continue };
                    let t = self.beat.pads.track;
                    let Some(tr) = self.beat.proj.tracks.get(t) else { continue };
                    let c = (tr.sound.default_note() as i32 / 12 * 12 + tr.octave as i32 * 12 + off as i32).clamp(0, 127) as u8;
                    let note = if tr.sound.is_drum() { tr.pad_note(self.beat.proj.root) } else { c };
                    if *pressed {
                        if !self.beat.keys_down.iter().any(|x| x.0 == *k) {
                            self.beat.keys_down.push((*k, note));
                            self.beat_note_on(t, note, 0.8, now);
                        }
                    } else if let Some(i) = self.beat.keys_down.iter().position(|x| x.0 == *k) {
                        let (_, n) = self.beat.keys_down.remove(i);
                        self.beat_note_off(t, n, now);
                    }
                }
            }
        }
    }

    /// Een MIDI-keyboard speelt het gekozen spoor (en neemt op als opnemen aan staat).
    pub(super) fn beat_midi(&mut self, m: KeyMsg, now: f64) {
        let t = self.beat.pads.track;
        let Some(tr) = self.beat.proj.tracks.get(t) else { return };
        // Drumspoor: elke toets speelt de drum van dat spoor.
        let (drum, pad) = (tr.sound.is_drum(), tr.pad_note(self.beat.proj.root));
        let map = |note: u8| if drum { pad } else { note };
        match m {
            KeyMsg::NoteOn { note, vel } => {
                let n = map(note);
                self.beat_note_on(t, n, vel as f32 / 127.0, now);
            }
            KeyMsg::NoteOff { note } => {
                let n = map(note);
                self.beat_note_off(t, n, now);
            }
            KeyMsg::Sustain(_) | KeyMsg::Raw(_) => {}
        }
    }

    fn beat_export_midi(&mut self) {
        let name = format!("{}.mid", super::safe_file_name(&self.beat.proj.name));
        let Some(path) = rfd::FileDialog::new().set_title("Beat bewaren als MIDI").set_file_name(name).add_filter("MIDI", &["mid"]).save_file() else { return };
        let loops = if self.beat.proj.chain_on && !self.beat.proj.chain.is_empty() { 1 } else { 4 };
        match std::fs::write(&path, beat::to_midi(&self.beat.proj, loops)) {
            Ok(()) => self.toast_good("MIDI-bestand bewaard"),
            Err(e) => self.toast_bad(format!("Bewaren mislukt: {e}")),
        }
    }

    fn beat_shift_octave(&mut self, by: i8) {
        let t = self.beat.pads.track;
        if let Some(tr) = self.beat.proj.tracks.get_mut(t) {
            tr.octave = (tr.octave + by).clamp(-3, 3);
            self.beat.dirty = true;
        }
    }

    fn beat_new(&mut self, now: f64) {
        if self.beat.dirty {
            self.beat_save(now);
        }
        if self.beat.seq.playing {
            self.beat_toggle_play(now);
        }
        let n = BeatProject::list().len() + 1;
        self.beat.proj = BeatProject::new(&format!("Beat {n}"));
        self.beat.id = BeatProject::new_id();
        self.beat.undo.clear();
        self.beat.redo.clear();
        self.beat_save(now);
    }

    fn beat_open(&mut self, id: &str, now: f64) {
        if self.beat.dirty {
            self.beat_save(now);
        }
        if let Some(p) = BeatProject::load(id) {
            if self.beat.seq.playing {
                self.beat_toggle_play(now);
            }
            self.beat.proj = p;
            self.beat.id = id.to_string();
            self.beat.undo.clear();
            self.beat.redo.clear();
            self.beat.prewarm_due = true;
            self.cfg.beat_last = Some(id.to_string());
        }
    }

    fn beat_export_wav(&mut self) {
        let name = format!("{}.wav", super::safe_file_name(&self.beat.proj.name));
        let Some(path) = rfd::FileDialog::new().set_title("Beat bewaren als WAV").set_file_name(name).add_filter("WAV", &["wav"]).save_file() else { return };
        let (proj, cache, bank, rate) = (self.beat.proj.clone(), self.beat.cache.clone(), self.beat.bank.clone(), self.game.audio_rate());
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let loops = if proj.chain_on && !proj.chain.is_empty() { 1 } else { 4 };
            let mix = beat::render_mix(&proj, &cache, bank.as_deref(), rate, loops);
            let r = crate::audio::engine::write_wav(&path, rate, &mix).map(|_| path).map_err(|e| e.to_string());
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.wav_job = Some(rx);
        self.toast_info("Beat wordt gemengd…");
    }

    // ---------- tekenen ----------

    pub(super) fn beat_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        theme::page_header(ui, "Beat maken", "Drums en instrumenten in 16 stappen · speel mee op de Launchpad", |ui| {
            if theme::button(ui, icon::EXPORT, "WAV").on_hover_text("Bewaar de beat als WAV (4 keer, of de hele rij)").clicked() {
                self.beat_export_wav();
            }
            if theme::button(ui, icon::EXPORT, "MIDI").on_hover_text("Bewaar de beat als MIDI-bestand voor FL Studio, Ableton, GarageBand… (4 keer, of de hele rij)").clicked() {
                self.beat_export_midi();
            }
            if theme::button(ui, icon::ADD, "Nieuw").clicked() {
                self.beat_new(now);
            }
            let list = self.beat.beats.get_or_insert_with(BeatProject::list).clone();
            let mut open: Option<String> = None;
            egui::ComboBox::from_id_salt("beat_open").width(170.0).selected_text(self.beat.proj.name.clone()).show_ui(ui, |ui| {
                for (id, name) in &list {
                    if ui.selectable_label(*id == self.beat.id, name).clicked() {
                        open = Some(id.clone());
                    }
                }
            });
            if let Some(id) = open {
                self.beat_open(&id, now);
            }
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("beat_scroll").auto_shrink([false, false]).show(ui, |ui| {
            self.beat_transport(ui, now);
            ui.add_space(10.0);
            ui.horizontal_top(|ui| {
                let pad_w = 300.0;
                let grid_w = (ui.available_width() - pad_w - 20.0).max(420.0);
                ui.allocate_ui_with_layout(Vec2::new(grid_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(grid_w);
                    self.beat_steps(ui, now);
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(pad_w);
                    self.beat_launchpad(ui, pad_w, now);
                });
            });
            ui.add_space(12.0);
            self.beat_track_editor(ui, now);
            ui.add_space(12.0);
            self.beat_project_card(ui, now);
        });
    }

    fn beat_transport(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let playing = self.beat.seq.playing;
            if theme::round_button(ui, if playing { icon::STOP } else { icon::PLAY }, if playing { "Stop (spatie)" } else { "Start (spatie)" }, 38.0).clicked() {
                self.beat_toggle_play(now);
            }
            if theme::record_button(ui, "Opnemen", self.beat.recording, now).on_hover_text("Speel op de drumpads of het toetsenbord; wat je speelt komt op de dichtstbijzijnde stap").clicked() {
                self.beat_toggle_record(now);
            }
            ui.add_space(6.0);
            ui.label(theme::dim("Tempo"));
            let mut bpm = self.beat.proj.bpm;
            if ui.add(egui::DragValue::new(&mut bpm).range(40.0..=240.0).speed(0.4).fixed_decimals(0).suffix(" BPM")).changed() {
                self.beat.proj.bpm = bpm;
                self.beat.dirty = true;
            }
            if ui.button("Tik").on_hover_text("Tik een paar keer in de maat om het tempo te zetten").clicked() {
                self.beat.taps.retain(|t| now - t < 2.5);
                self.beat.taps.push(now);
                if self.beat.taps.len() >= 3 {
                    let n = self.beat.taps.len();
                    let avg = (self.beat.taps[n - 1] - self.beat.taps[0]) / (n - 1) as f64;
                    if avg > 0.2 {
                        self.beat.proj.bpm = (60.0 / avg).clamp(40.0, 240.0).round() as f32;
                        self.beat.dirty = true;
                    }
                }
            }
            ui.add_space(6.0);
            ui.label(theme::dim("Swing"));
            ui.spacing_mut().slider_width = 90.0;
            let mut sw = self.beat.proj.swing;
            if ui.add(egui::Slider::new(&mut sw, 0.0..=0.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))).changed() {
                self.beat.proj.swing = sw;
                self.beat.dirty = true;
            }
            if theme::pill(ui, &theme::icon_text(icon::METRONOME, "Klik"), self.beat.proj.metronome).clicked() {
                self.beat.proj.metronome = !self.beat.proj.metronome;
                self.beat.dirty = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(theme::overline("Patroon"));
            ui.add_space(2.0);
            for i in 0..PATTERNS {
                let sel = i == self.beat.proj.current;
                let empty = self.beat.proj.patterns[i].is_empty();
                let playing = self.beat.seq.position(now).is_some_and(|(p, _)| p == i);
                let label = if playing && !sel { format!("{} ·", beat::pattern_name(i)) } else { beat::pattern_name(i) };
                let r = theme::pill(ui, &label, sel).on_hover_text(if empty { "Leeg patroon" } else { "Klik om te bewerken; met 'Rij' achter elkaar spelen" });
                if r.clicked() {
                    self.beat.proj.current = i;
                    self.beat.dirty = true;
                }
            }
            ui.add_space(8.0);
            let cur = self.beat.proj.current;
            if theme::icon_button(ui, icon::COPY, "Kopieer naar het volgende lege patroon").clicked() {
                let to = (0..PATTERNS).map(|k| (cur + 1 + k) % PATTERNS).find(|k| self.beat.proj.patterns[*k].is_empty());
                match to {
                    Some(to) => {
                        self.beat_edit(|b| b.copy_pattern(cur, to));
                        self.beat.proj.current = to;
                        self.toast_good(format!("Gekopieerd naar {}", beat::pattern_name(to)));
                    }
                    None => self.toast_info("Er is geen leeg patroon meer"),
                }
            }
            if theme::icon_button(ui, icon::DELETE, "Dit patroon leegmaken").clicked() {
                self.beat_edit(|b| b.clear_pattern(cur));
            }
            if theme::icon_button(ui, icon::DICE, "Voorbeeldbeat in dit patroon").clicked() {
                self.beat_edit(|b| b.example(cur));
            }
            ui.add_space(4.0);
            ui.add_enabled_ui(!self.beat.undo.is_empty(), |ui| {
                if theme::icon_button(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)").clicked() {
                    self.beat_undo();
                }
            });
            ui.add_enabled_ui(!self.beat.redo.is_empty(), |ui| {
                if theme::icon_button(ui, icon::REDO, "Opnieuw (Ctrl+Y)").clicked() {
                    self.beat_redo();
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if theme::pill(ui, &theme::icon_text(icon::LOOP, "Rij"), self.beat.proj.chain_on).on_hover_text("Patronen achter elkaar spelen, zoals een heel nummer").clicked() {
                self.beat.proj.chain_on = !self.beat.proj.chain_on;
                self.beat.dirty = true;
            }
            if self.beat.proj.chain_on {
                let pos = self.beat.seq.position(now);
                if self.beat.proj.chain.is_empty() {
                    ui.label(theme::small_label("Klik hieronder op de patronen in de volgorde waarin ze moeten spelen"));
                }
                let chain = self.beat.proj.chain.clone();
                let mut remove: Option<usize> = None;
                for (k, p) in chain.iter().enumerate() {
                    let active = pos.is_some_and(|(pp, _)| pp == *p);
                    let txt = RichText::new(beat::pattern_name(*p)).family(theme::semibold()).color(if active { theme::ACCENT() } else { theme::TEXT() });
                    if ui.add(egui::Button::new(txt).fill(theme::RAISED()).corner_radius(CornerRadius::same(6))).on_hover_text("Klik om weg te halen").clicked() {
                        remove = Some(k);
                    }
                }
                if let Some(k) = remove {
                    self.beat_edit(|b| {
                        b.chain.remove(k);
                    });
                }
                ui.add_space(6.0);
                ui.label(theme::small_label("Toevoegen:"));
                for i in 0..PATTERNS {
                    if ui.small_button(beat::pattern_name(i)).clicked() {
                        self.beat_edit(|b| b.chain.push(i));
                    }
                }
                if !chain.is_empty() && theme::icon_button(ui, icon::CLOSE, "Rij leegmaken").clicked() {
                    self.beat_edit(|b| b.chain.clear());
                }
            }
        });
    }

    /// Het stappenraster: per spoor een rij met 16 stappen.
    fn beat_steps(&mut self, ui: &mut egui::Ui, now: f64) {
        let look = self.beat.look(now);
        let shown = BeatPads::shown_pattern(&self.beat.proj, &look);
        let play_step = look.pos.filter(|(p, _)| *p == shown).map(|(_, s)| s);
        let head_w = 190.0;
        let w = ui.available_width();
        let cell = ((w - head_w - 3.0 * 6.0) / STEPS as f32).clamp(18.0, 64.0);
        let row_h = 34.0;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let (pressed, down, secondary) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.secondary_pressed()));
        if !down {
            self.beat.drag_paint = None;
            self.beat.painted.clear();
        }
        let mut toggles: Vec<(usize, usize)> = Vec::new();
        let mut accents: Vec<(usize, usize)> = Vec::new();
        for t in 0..TRACKS {
            let tr = self.beat.proj.tracks[t].clone();
            let selected = self.beat.pads.track == t;
            let audible = self.beat.proj.audible(t);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // Kop: kleur, naam, dempen/solo.
                let (hr, hresp) = ui.allocate_exact_size(Vec2::new(head_w - 60.0, row_h), Sense::click());
                let p = ui.painter();
                if selected {
                    p.rect_filled(hr, CornerRadius::same(8), theme::HOVER());
                } else if hresp.hovered() {
                    p.rect_filled(hr, CornerRadius::same(8), theme::RAISED());
                }
                let fl = look.flash[t];
                let dot = track_color(&tr).gamma_multiply(if audible { 1.0 } else { 0.3 });
                p.circle_filled(hr.left_center() + Vec2::new(14.0, 0.0), 5.0 + 2.0 * fl, dot);
                let name = super::short(&tr.name, 16);
                p.text(
                    hr.left_center() + Vec2::new(28.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    name,
                    egui::FontId::new(13.0, if selected { theme::semibold() } else { egui::FontFamily::Proportional }),
                    if audible { theme::TEXT() } else { theme::FAINT() },
                );
                if hresp.clicked() {
                    self.beat.pads.track = t;
                }
                if hresp.clicked() && !self.beat.seq.playing {
                    let note = tr.pad_note(self.beat.proj.root);
                    self.beat_preview(t, note, 0.3, now);
                }
                let mut mute = tr.mute;
                let mut solo = tr.solo;
                if small_toggle(ui, "M", mute, theme::BAD).on_hover_text("Dempen").clicked() {
                    mute = !mute;
                }
                if small_toggle(ui, "S", solo, theme::ACCENT()).on_hover_text("Alleen dit spoor").clicked() {
                    solo = !solo;
                }
                if mute != tr.mute || solo != tr.solo {
                    let x = &mut self.beat.proj.tracks[t];
                    x.mute = mute;
                    x.solo = solo;
                    self.beat.dirty = true;
                }
                // Stappen.
                let total_w = cell * STEPS as f32 + 3.0 * 6.0;
                let (rr, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::click_and_drag());
                let p = ui.painter();
                for s in 0..STEPS {
                    let x = rr.left() + s as f32 * cell + (s / 4) as f32 * 6.0;
                    let r = Rect::from_min_size(Pos2::new(x + 2.0, rr.top() + 3.0), Vec2::new(cell - 4.0, row_h - 6.0));
                    let on = self.beat.proj.has_step(shown, t, s);
                    let accent = on && self.beat.proj.accent_at(shown, t, s);
                    let base = track_color(&tr);
                    let fill = if on {
                        let c = if accent { base.lerp_to_gamma(Color32::WHITE, 0.3) } else { base };
                        if audible { c } else { c.gamma_multiply(0.35) }
                    } else if (s / 4) % 2 == 0 {
                        theme::RAISED()
                    } else {
                        theme::HOVER()
                    };
                    p.rect_filled(r, CornerRadius::same(5), fill);
                    if accent {
                        p.circle_filled(r.center_top() + Vec2::new(0.0, 6.0), 2.5, Color32::WHITE);
                    }
                    if play_step == Some(s) {
                        p.rect_stroke(r.expand(1.0), CornerRadius::same(6), Stroke::new(2.0, theme::TEXT()), StrokeKind::Outside);
                    }
                    // Pitched: aantal noten op deze stap als stipjes.
                    if on && tr.sound.pitched() && !tr.sound.is_drum() {
                        let n = self.beat.proj.lane(shown, t).iter().filter(|h| h.step as usize == s).count();
                        if n > 1 {
                            p.text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(11.0), Color32::from_black_alpha(170));
                        }
                    }
                    if let Some(pos) = pointer
                        && r.expand(2.0).contains(pos)
                    {
                        if pressed {
                            self.beat.drag_paint = Some(!on);
                            self.beat.painted = vec![(t, s)];
                            toggles.push((t, s));
                            self.beat.pads.track = t;
                        } else if down
                            && let Some(paint) = self.beat.drag_paint
                            && !self.beat.painted.contains(&(t, s))
                        {
                            self.beat.painted.push((t, s));
                            if on != paint {
                                toggles.push((t, s));
                            }
                        } else if secondary && on {
                            accents.push((t, s));
                        }
                    }
                }
            });
        }
        if !toggles.is_empty() {
            let first = toggles[0];
            let preview = !self.beat.seq.playing && toggles.len() == 1 && !self.beat.proj.has_step(shown, first.0, first.1);
            self.beat_edit(|b| {
                for (t, s) in &toggles {
                    b.toggle_step(shown, *t, *s);
                }
            });
            if preview {
                let note = self.beat.proj.tracks[first.0].pad_note(self.beat.proj.root);
                self.beat_preview(first.0, note, 0.25, now);
            }
        }
        if !accents.is_empty() {
            self.beat_edit(|b| {
                for (t, s) in &accents {
                    b.toggle_accent(shown, *t, *s);
                }
            });
        }
        ui.add_space(4.0);
        ui.label(theme::small_label("Klik of sleep = stappen aan/uit · rechtsklik = accent (harder) · klik op een naam om het spoor te kiezen"));
    }

    fn beat_launchpad(&mut self, ui: &mut egui::Ui, size: f32, now: f64) {
        let frame = self.beat_frame(now);
        let icons = [icon::PLAY, icon::RECORD, "1–8", "9–16", icon::GRID, icon::DRUM, icon::KEYBOARD, icon::METRONOME];
        let opts = pad_view::PadOptions { top_icons: Some(icons), ..Default::default() };
        let mut st = std::mem::take(&mut self.beat.pad_state);
        let r = pad_view::launchpad(ui, &frame, size, &mut st, &opts);
        self.beat.pad_state = st;
        for p in &r.pressed {
            self.beat_event(PadEvent { pad: *p, pressed: true, velocity: 100 }, now);
        }
        for p in &r.released {
            self.beat_event(PadEvent { pad: *p, pressed: false, velocity: 0 }, now);
        }
        ui.add_space(8.0);
        let cur = PadView::ALL.iter().position(|v| *v == self.beat.pads.view).unwrap_or(0);
        let names: Vec<&str> = PadView::ALL.iter().map(|v| v.name()).collect();
        if let Some(i) =
            theme::segmented(ui, &names, cur, &["Elke rij een spoor, elke kolom een stap", "Patronen, dempen en 8 grote pads om live te spelen", "Toetsenbord in de toonladder voor het gekozen spoor"])
        {
            self.beat.pads.view = PadView::ALL[i];
        }
        ui.add_space(4.0);
        let hint = match self.beat.pads.view {
            PadView::Steps => "Bovenrij: start · opnemen · stap 1–8 · 9–16 · weergave · klik. Rechts: dempen.",
            PadView::Drums => "Rij 1: patronen A–H · rij 2: dempen · onderaan: speel de 8 sporen.",
            PadView::Keys => "Rechts: kies het spoor. Elke rij ligt een kwart hoger. Ook op je toetsenbord: A W S E D F … (Z/X = octaaf).",
        };
        ui.label(theme::small_label(hint));
    }

    /// Instellingen van het gekozen spoor + pianorol.
    fn beat_track_editor(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.beat.pads.track.min(TRACKS - 1);
        let tr = self.beat.proj.tracks[t].clone();
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 6.0, track_color(&tr));
                let mut name = tr.name.clone();
                if ui.add(egui::TextEdit::singleline(&mut name).desired_width(170.0).font(egui::FontId::new(15.0, theme::semibold()))).changed() {
                    self.beat.proj.tracks[t].name = name;
                    self.beat.dirty = true;
                }
                ui.add_space(10.0);
                let mode = match tr.sound {
                    Sound::Drum { .. } => 0,
                    Sound::Synth(_) => 1,
                    Sound::Font { .. } => 2,
                };
                if let Some(m) =
                    theme::segmented(ui, &["Drum", "Instrument", "SoundFont"], mode, &["Ingebouwde drumklanken", "Ingebouwde synthesizers (geen download)", "Echte instrumenten uit een SoundFont"])
                {
                    let new = match m {
                        0 => Sound::drum(DrumSound::Kick),
                        1 => Sound::Synth(Synth::Piano),
                        _ => match &self.beat.bank {
                            Some(b) => {
                                let p = b.preset(0, 0).or(b.presets.first()).cloned();
                                p.map(|p| Sound::Font { bank: p.bank, patch: p.patch, name: p.name }).unwrap_or(Sound::Font { bank: 0, patch: 0, name: "Piano".into() })
                            }
                            None => Sound::Font { bank: 0, patch: 0, name: "Piano".into() },
                        },
                    };
                    self.beat_set_sound(t, new);
                }
                ui.add_space(10.0);
                ui.label(theme::dim("Volume"));
                ui.spacing_mut().slider_width = 110.0;
                let mut v = tr.volume;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.2).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))).changed() {
                    self.beat.proj.tracks[t].volume = v;
                    self.beat.dirty = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let p = self.beat.proj.current;
                    if theme::icon_button(ui, icon::DELETE, "Dit spoor in dit patroon leegmaken").clicked() {
                        self.beat_edit(|b| b.clear_track(p, t));
                    }
                    if theme::icon_button(ui, icon::NEXT, "Alles een stap later").clicked() {
                        self.beat_edit(|b| b.shift_track(p, t, 1));
                    }
                    if theme::icon_button(ui, icon::PREV, "Alles een stap eerder").clicked() {
                        self.beat_edit(|b| b.shift_track(p, t, -1));
                    }
                });
            });
            ui.add_space(8.0);
            match tr.sound.clone() {
                Sound::Drum { sound, tune, decay } => {
                    ui.horizontal(|ui| {
                        ui.label(theme::dim("Klank"));
                        let mut pick = sound;
                        egui::ComboBox::from_id_salt("beat_drum").width(170.0).height(420.0).selected_text(sound.name()).show_ui(ui, |ui| {
                            for kind in crate::analysis::stems::DrumKind::ALL {
                                ui.label(theme::overline(kind.name()));
                                for s in DrumSound::ALL.into_iter().filter(|s| s.kind() == kind) {
                                    ui.selectable_value(&mut pick, s, s.name());
                                }
                            }
                        });
                        ui.add_space(10.0);
                        ui.label(theme::dim("Toonhoogte"));
                        let mut tu = tune;
                        let r1 = ui.add(egui::Slider::new(&mut tu, -12.0..=12.0).step_by(1.0).custom_formatter(|v, _| if v == 0.0 { "normaal".into() } else { format!("{v:+.0}") }));
                        ui.add_space(10.0);
                        ui.label(theme::dim("Lengte"));
                        let mut de = decay;
                        let r2 = ui.add(egui::Slider::new(&mut de, 0.25..=3.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                        if pick != sound {
                            self.beat_set_sound(t, Sound::Drum { sound: pick, tune: tu, decay: de });
                            self.beat_preview(t, 60, 0.3, now);
                        } else if r1.changed() || r2.changed() {
                            self.beat.proj.tracks[t].sound = Sound::Drum { sound, tune: tu, decay: de };
                            self.beat.dirty = true;
                            self.beat.prewarm_due = true;
                        }
                        if r1.drag_stopped() || r2.drag_stopped() {
                            self.beat_preview(t, 60, 0.3, now);
                        }
                    });
                }
                Sound::Synth(s) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for x in Synth::ALL {
                            if theme::pill(ui, x.name(), x == s).clicked() && x != s {
                                self.beat_set_sound(t, Sound::Synth(x));
                                let n = self.beat.proj.tracks[t].base_note(self.beat.proj.root);
                                self.beat_preview(t, n, 0.5, now);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    self.beat_octave_row(ui, t);
                }
                Sound::Font { bank, patch, .. } => {
                    self.beat_font_picker(ui, t, bank, patch, now);
                }
            }
            ui.add_space(10.0);
            self.beat_fx(ui, t);
            let tr = self.beat.proj.tracks[t].clone();
            if tr.sound.pitched() && !tr.sound.is_drum() {
                ui.add_space(10.0);
                self.beat_piano_roll(ui, t, now);
            }
        });
    }

    /// Effecten van het gekozen spoor, plus de gedeelde echo en galm.
    fn beat_fx(&mut self, ui: &mut egui::Ui, t: usize) {
        let fx = self.beat.proj.tracks[t].fx;
        ui.horizontal(|ui| {
            if theme::pill(ui, &theme::icon_text(icon::SLIDERS, "Effecten"), self.beat.show_fx).on_hover_text("Galm, echo, filter, vervorming en links/rechts voor dit spoor").clicked() {
                self.beat.show_fx = !self.beat.show_fx;
            }
            if !self.beat.show_fx {
                let mut parts = Vec::new();
                if fx.reverb > 0.0 {
                    parts.push(format!("galm {:.0}%", fx.reverb * 100.0));
                }
                if fx.delay > 0.0 {
                    parts.push(format!("echo {:.0}%", fx.delay * 100.0));
                }
                if fx.tone < 0.99 {
                    parts.push("filter".to_string());
                }
                if fx.lowcut > 0.01 {
                    parts.push("lage tonen weg".to_string());
                }
                if fx.drive > 0.01 {
                    parts.push("vervorming".to_string());
                }
                if fx.pan.abs() > 0.02 {
                    parts.push(if fx.pan < 0.0 { "links".to_string() } else { "rechts".to_string() });
                }
                ui.label(theme::small_label(if parts.is_empty() { "geen".to_string() } else { parts.join(" · ") }));
            }
        });
        if self.beat.show_fx {
            ui.add_space(6.0);
            let mut f = fx;
            if fxview::track_fx(ui, &mut f) {
                self.beat.proj.tracks[t].fx = f;
                self.beat.dirty = true;
            }
            ui.add_space(4.0);
            ui.label(theme::overline("Gedeeld door alle sporen"));
            let mut m = self.beat.proj.fx;
            if fxview::master_fx(ui, &mut m) {
                self.beat.proj.fx = m;
                self.beat.dirty = true;
            }
        }
    }

    fn beat_octave_row(&mut self, ui: &mut egui::Ui, t: usize) {
        ui.horizontal(|ui| {
            ui.label(theme::dim("Octaaf"));
            let mut o = self.beat.proj.tracks[t].octave as i32;
            if ui.add(egui::DragValue::new(&mut o).range(-3..=3).speed(0.05)).changed() {
                self.beat.proj.tracks[t].octave = o as i8;
                self.beat.dirty = true;
            }
            ui.add_space(14.0);
            ui.label(theme::dim("Toonsoort"));
            let mut root = self.beat.proj.root;
            egui::ComboBox::from_id_salt("beat_root").width(60.0).selected_text(beat::NOTE_NAMES[root as usize % 12]).show_ui(ui, |ui| {
                for (i, n) in beat::NOTE_NAMES.iter().enumerate() {
                    ui.selectable_value(&mut root, i as u8, *n);
                }
            });
            let mut sc = self.beat.proj.scale;
            egui::ComboBox::from_id_salt("beat_scale").width(170.0).selected_text(sc.name()).show_ui(ui, |ui| {
                for s in Scale::ALL {
                    ui.selectable_value(&mut sc, s, s.name());
                }
            });
            if root != self.beat.proj.root || sc != self.beat.proj.scale {
                self.beat.proj.root = root;
                self.beat.proj.scale = sc;
                self.beat.dirty = true;
            }
            theme::info(ui, "Het toetsenbord op de Launchpad gebruikt alleen tonen uit deze toonladder, dus alles klinkt samen goed.");
        });
    }

    fn beat_set_sound(&mut self, t: usize, sound: Sound) {
        self.beat_edit(|b| {
            let tr = &mut b.tracks[t];
            if tr.name == tr.sound.name() || tr.name.is_empty() {
                tr.name = sound.name();
            }
            tr.sound = sound;
        });
    }

    fn beat_font_picker(&mut self, ui: &mut egui::Ui, t: usize, bank: u16, patch: u8, now: f64) {
        let Some(sb) = self.beat.bank.clone() else {
            self.beat_font_missing(ui);
            return;
        };
        ui.horizontal(|ui| {
            ui.label(theme::dim("Zoeken"));
            ui.add(egui::TextEdit::singleline(&mut self.beat.sf_search).hint_text("piano, trompet, gitaar, drums…").desired_width(220.0));
            ui.add_space(8.0);
            ui.label(theme::small_label(format!("{} · {} instrumenten", sb.name, sb.presets.len())));
        });
        ui.add_space(6.0);
        let q = self.beat.sf_search.to_lowercase();
        let mut pick: Option<inst::FontPreset> = None;
        egui::ScrollArea::vertical().id_salt("beat_sf").max_height(170.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for p in sb.presets.iter().filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q) || (p.is_kit() && ("drums".contains(&q) || "drumstel".contains(&q)))) {
                    let label = if p.is_kit() { format!("{} (drumstel)", p.name) } else { p.name.clone() };
                    if theme::pill(ui, &label, p.bank == bank && p.patch == patch).clicked() {
                        pick = Some(p.clone());
                    }
                }
            });
        });
        if let Some(p) = pick {
            let kit = p.is_kit();
            self.beat_set_sound(t, Sound::Font { bank: p.bank, patch: p.patch, name: p.name });
            let n = self.beat.proj.tracks[t].pad_note(self.beat.proj.root);
            self.beat_preview(t, n, if kit { 0.3 } else { 0.6 }, now);
        }
        ui.add_space(6.0);
        let tr = self.beat.proj.tracks[t].clone();
        if tr.sound.is_drum() {
            ui.horizontal(|ui| {
                ui.label(theme::dim("Drum"));
                let mut dn = tr.drum_note;
                egui::ComboBox::from_id_salt("beat_gm").width(170.0).height(380.0).selected_text(beat::gm_drum_name(dn)).show_ui(ui, |ui| {
                    for (n, name) in beat::GM_DRUMS {
                        ui.selectable_value(&mut dn, n, name);
                    }
                });
                if dn != tr.drum_note {
                    let p = self.beat.proj.current;
                    self.beat_edit(|b| {
                        b.tracks[t].drum_note = dn;
                        // Bestaande stappen van dit spoor spelen meteen de nieuwe drum.
                        for pt in &mut b.patterns {
                            for h in pt.lanes[t].iter_mut() {
                                h.note = dn;
                            }
                        }
                        let _ = p;
                    });
                    self.beat_preview(t, dn, 0.3, now);
                }
            });
        } else {
            self.beat_octave_row(ui, t);
        }
    }

    /// Nog geen SoundFont: uitleg + downloaden of zelf kiezen.
    pub(super) fn beat_font_missing(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::strong("Echte instrumenten met GeneralUser GS"));
        ui.label(theme::dim("128 instrumenten (piano, strijkers, trompet, gitaar, orgel, synths…) en drumstellen. Gratis, eenmalig ± 32 MB."));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(_rx) = &self.beat.download_job {
                let got = std::fs::metadata(inst::generaluser_partial()).map(|m| m.len()).unwrap_or(0);
                let frac = got as f32 / inst::GENERALUSER_SIZE as f32;
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                theme::progress_bar(ui, 220.0, frac.clamp(0.0, 1.0), theme::ACCENT());
                ui.label(theme::small_label(format!("{:.0} van 32 MB", got as f64 / 1_048_576.0)));
            } else if self.beat.bank_job.is_some() {
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                ui.label(theme::small_label("SoundFont laden…"));
            } else {
                if theme::primary_button(ui, icon::IMPORT, "Downloaden (32 MB)").clicked() {
                    self.beat_download();
                }
                if theme::button(ui, icon::FOLDER, "Eigen .sf2 kiezen").clicked()
                    && let Some(p) = rfd::FileDialog::new().set_title("SoundFont kiezen").add_filter("SoundFont", &["sf2"]).pick_file()
                {
                    self.beat_load_bank(p);
                }
            }
        });
        ui.add_space(4.0);
        ui.label(theme::small_label("GeneralUser GS is gemaakt door S. Christian Collins en komt van zijn GitHub-pagina."));
    }

    /// Pianorol: 16 stappen × 2 octaven voor het gekozen spoor.
    fn beat_piano_roll(&mut self, ui: &mut egui::Ui, t: usize, now: f64) {
        let tr = self.beat.proj.tracks[t].clone();
        let p = self.beat.proj.current;
        let rows = 24usize;
        // Ander spoor of andere klank: beginnen waar de noten al staan (anders net onder de
        // grondtoon). Tijdens het klikken blijft het beeld stil staan.
        let who = (t, p, tr.sound.name());
        if self.beat.roll_for.as_ref() != Some(&who) {
            let notes: Vec<i32> = self.beat.proj.lane(p, t).iter().map(|h| h.note as i32).collect();
            self.beat.roll_anchor = match (notes.iter().min(), notes.iter().max()) {
                (Some(lo), Some(hi)) if hi - lo < rows as i32 => (lo + hi) / 2 - rows as i32 / 2,
                (Some(lo), _) => lo - 2,
                _ => tr.base_note(self.beat.proj.root) as i32 - 5,
            };
            self.beat.roll_offset = 0;
            self.beat.roll_for = Some(who);
        }
        let base = self.beat.roll_anchor + self.beat.roll_offset;
        let low = base.clamp(0, 127 - rows as i32) as u8;
        ui.horizontal(|ui| {
            ui.label(theme::overline("Pianorol"));
            ui.add_space(8.0);
            if theme::icon_button_sized(ui, "\u{E70E}", "Hoger", 26.0, false).clicked() {
                self.beat.roll_offset += 12;
            }
            if theme::icon_button_sized(ui, "\u{E70D}", "Lager", 26.0, false).clicked() {
                self.beat.roll_offset -= 12;
            }
            ui.add_space(8.0);
            ui.label(theme::dim("Nieuwe noten"));
            let lens = [(1u8, "1/16"), (2, "1/8"), (4, "1/4"), (8, "1/2"), (16, "hele maat")];
            let cur = lens.iter().position(|l| l.0 == self.beat.new_len).unwrap_or(0);
            let names: Vec<&str> = lens.iter().map(|l| l.1).collect();
            if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                self.beat.new_len = lens[i].0;
            }
        });
        ui.add_space(4.0);
        let label_w = 44.0;
        let w = ui.available_width();
        let cell_w = ((w - label_w - 3.0 * 4.0) / STEPS as f32).clamp(16.0, 72.0);
        let cell_h = 15.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(label_w + cell_w * STEPS as f32 + 12.0, cell_h * rows as f32), Sense::click());
        let painter = ui.painter_at(rect);
        let x_of = |s: usize| rect.left() + label_w + s as f32 * cell_w + (s / 4) as f32 * 4.0;
        let play_step = self.beat.seq.position(now).filter(|(pp, _)| *pp == p).map(|(_, s)| s);
        for k in 0..rows {
            let note = low + (rows - 1 - k) as u8;
            let y = rect.top() + k as f32 * cell_h;
            let in_scale = self.beat.proj.scale.contains(self.beat.proj.root, note);
            let is_root = (note as i32 - self.beat.proj.root as i32).rem_euclid(12) == 0;
            let lr = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(label_w - 4.0, cell_h - 1.0));
            painter.text(
                lr.right_center() - Vec2::new(4.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                beat::note_name(note),
                egui::FontId::proportional(10.5),
                if is_root { theme::TEXT() } else { theme::FAINT() },
            );
            for s in 0..STEPS {
                let r = Rect::from_min_size(Pos2::new(x_of(s) + 1.0, y + 1.0), Vec2::new(cell_w - 2.0, cell_h - 2.0));
                // De kaart zelf is RAISED: de vakjes moeten daar duidelijk van afwijken.
                let fill = if is_root {
                    theme::PRESSED()
                } else if in_scale {
                    theme::HOVER()
                } else {
                    theme::PANEL()
                };
                painter.rect_filled(r, CornerRadius::same(2), fill);
                if play_step == Some(s) {
                    painter.rect_filled(r, CornerRadius::same(2), theme::TEXT().gamma_multiply(0.08));
                }
            }
        }
        let lane: Vec<Hit> = self.beat.proj.lane(p, t).to_vec();
        for h in &lane {
            if h.note < low || h.note >= low + rows as u8 {
                continue;
            }
            let k = rows - 1 - (h.note - low) as usize;
            let y = rect.top() + k as f32 * cell_h;
            let end = (h.step as usize + h.len as usize).min(STEPS);
            let x0 = x_of(h.step as usize) + 1.0;
            let x1 = x_of(end - 1) + cell_w - 1.0;
            let r = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1, y + cell_h - 1.0));
            painter.rect_filled(r, CornerRadius::same(3), track_color(&tr));
            painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, Color32::from_black_alpha(60)), StrokeKind::Inside);
        }
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let k = ((pos.y - rect.top()) / cell_h).floor() as usize;
            let s = (0..STEPS).rev().find(|s| pos.x >= x_of(*s));
            if let (true, Some(s)) = (k < rows, s.filter(|_| pos.x >= rect.left() + label_w)) {
                let note = low + (rows - 1 - k) as u8;
                // Klik op een bestaande noot (ook op zijn staart) = weghalen.
                let existing = lane.iter().find(|h| h.note == note && (h.step as usize..h.step as usize + h.len as usize).contains(&s)).copied();
                match existing {
                    Some(h) => self.beat_edit(|b| {
                        b.toggle_note(p, t, h.step as usize, h.note, h.len);
                    }),
                    None => {
                        let len = self.beat.new_len;
                        self.beat_edit(|b| {
                            b.toggle_note(p, t, s, note, len);
                        });
                        let secs = (len as f64 * self.beat.proj.step_len()) as f32;
                        self.beat_preview(t, note, secs.max(0.15), now);
                    }
                }
            }
        }
        ui.add_space(2.0);
        ui.label(theme::small_label("Klik = noot zetten of weghalen · meerdere noten op één stap = akkoord · lichtere rijen horen bij de toonladder"));
    }

    /// Naam, verwijderen en de SoundFont.
    fn beat_project_card(&mut self, ui: &mut egui::Ui, now: f64) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::dim("Naam"));
                let mut n = self.beat.proj.name.clone();
                if ui.add(egui::TextEdit::singleline(&mut n).desired_width(200.0)).changed() {
                    self.beat.proj.name = n;
                    self.beat.dirty = true;
                }
                ui.add_space(12.0);
                let sf = match (&self.beat.bank, self.beat.download_job.is_some() || self.beat.bank_job.is_some()) {
                    (Some(b), _) => format!("SoundFont: {}", b.name),
                    (None, true) => "SoundFont wordt geladen…".into(),
                    (None, false) => "Geen SoundFont (ingebouwde klanken werken altijd)".into(),
                };
                ui.label(theme::small_label(sf));
                if self.beat.bank.is_some()
                    && ui.small_button("Andere .sf2").clicked()
                    && let Some(p) = rfd::FileDialog::new().set_title("SoundFont kiezen").add_filter("SoundFont", &["sf2"]).pick_file()
                {
                    self.beat_load_bank(p);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.beat.confirm_delete { "Echt verwijderen?" } else { "Beat verwijderen" };
                    let r = ui.add(
                        egui::Button::new(RichText::new(theme::icon_text(icon::DELETE, label)).color(if self.beat.confirm_delete { theme::BAD } else { theme::MUTED() }))
                            .corner_radius(CornerRadius::same(theme::PILL)),
                    );
                    if r.clicked() {
                        if self.beat.confirm_delete {
                            BeatProject::delete(&self.beat.id);
                            self.beat.confirm_delete = false;
                            self.beat.dirty = false;
                            let next = BeatProject::list().into_iter().next();
                            match next {
                                Some((id, _)) => self.beat_open(&id, now),
                                None => self.beat_new(now),
                            }
                            self.beat.beats = None;
                            self.toast_info("Beat verwijderd");
                        } else {
                            self.beat.confirm_delete = true;
                        }
                    }
                    if !r.hovered() && !r.clicked() && ui.input(|i| i.pointer.any_click()) {
                        self.beat.confirm_delete = false;
                    }
                });
            });
        });
    }
}

fn o_time(o: &SeqOut) -> f64 {
    match o {
        SeqOut::Note { time, .. } | SeqOut::Click { time, .. } => *time,
    }
}

/// Klein rond knopje (M/S) dat aan of uit staat.
fn small_toggle(ui: &mut egui::Ui, text: &str, on: bool, color: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let fill = if on {
        color
    } else if resp.hovered() {
        theme::HOVER()
    } else {
        theme::RAISED()
    };
    ui.painter().circle_filled(r.center(), 11.0, fill);
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::new(11.0, theme::semibold()), if on { Color32::WHITE } else { theme::MUTED() });
    resp
}
