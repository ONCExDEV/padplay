//! Instellingen, netjes per categorie: links de categorieën, rechts korte rijen met een
//! schakelaar of keuze. Uitleg staat in de (i) of bij het aanwijzen, niet in lange zinnen.

use super::App;
use super::theme::{self, ThemeMode, icon};
use crate::audio::engine::{BUFFER_CHOICES, GROUP_LISTEN, PlayOpts, SLOT_NONE, buffer_label};
use crate::audio::{AudioEngine, engine::output_device_names};
use crate::device::{LedColor, LinkState, ManualPorts, Model, Rgb};
use crate::game::{ButtonAction, ButtonMap, GuideColors, HintStyle, IdleStyle};
use crate::song::LayoutStyle;
use eframe::egui::{self, RichText};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    Launchpad,
    Light,
    Layout,
    Buttons,
    Play,
    Sound,
    Look,
    Keys,
    Extras,
    Backup,
    Data,
    Ai,
}

impl SettingsPage {
    pub(super) const ALL: [SettingsPage; 12] = [
        SettingsPage::Launchpad,
        SettingsPage::Light,
        SettingsPage::Layout,
        SettingsPage::Play,
        SettingsPage::Buttons,
        SettingsPage::Sound,
        SettingsPage::Look,
        SettingsPage::Keys,
        SettingsPage::Extras,
        SettingsPage::Backup,
        SettingsPage::Data,
        SettingsPage::Ai,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            SettingsPage::Launchpad => "Launchpad",
            SettingsPage::Buttons => "Knoppen",
            SettingsPage::Play => "Spelen",
            SettingsPage::Light => "Licht",
            SettingsPage::Layout => "Indeling",
            SettingsPage::Sound => "Geluid",
            SettingsPage::Look => "Weergave",
            SettingsPage::Keys => "Sneltoetsen",
            SettingsPage::Extras => "Onderdelen",
            SettingsPage::Backup => "Back-up",
            SettingsPage::Data => "Opslag",
            SettingsPage::Ai => "AI",
        }
    }

    /// Hoort alleen bij het onderdeel Spelen (dat standaard uit staat)?
    pub(super) fn only_play(self) -> bool {
        matches!(self, SettingsPage::Play | SettingsPage::Buttons)
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            SettingsPage::Launchpad => icon::GRID,
            SettingsPage::Buttons => icon::SLIDERS,
            SettingsPage::Play => icon::GAME,
            SettingsPage::Light => icon::BRIGHTNESS,
            SettingsPage::Layout => icon::DICE,
            SettingsPage::Sound => icon::SPEAKER,
            SettingsPage::Look => icon::EYE,
            SettingsPage::Keys => icon::KEYBOARD,
            SettingsPage::Extras => icon::IMPORT,
            SettingsPage::Backup => icon::SAVE,
            SettingsPage::Data => icon::FOLDER,
            SettingsPage::Ai => icon::BOLT,
        }
    }
}

/// Eén rij: label links (uitleg bij aanwijzen), bediening rechts.
pub(super) fn row(ui: &mut egui::Ui, label: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        let r = ui.label(RichText::new(label).size(13.0).color(theme::TEXT().gamma_multiply(0.9)));
        if !help.is_empty() {
            r.on_hover_text(help);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

/// Rij met een aan/uit-schakelaar.
pub(super) fn switch(ui: &mut egui::Ui, label: &str, help: &str, value: &mut bool) {
    row(ui, label, help, |ui| {
        theme::toggle(ui, value);
    });
}

pub(super) fn guide_color_settings(ui: &mut egui::Ui, colors: &mut GuideColors) -> bool {
    let before = *colors;
    for (label, value, default) in [("Aanloopkleur", &mut colors.approach, Rgb::CYAN), ("Tweede kleur vlak vóór de druk", &mut colors.hit, Rgb::WHITE)] {
        let mut enabled = value.is_some();
        switch(ui, label, "", &mut enabled);
        if enabled {
            let c = value.get_or_insert(default);
            ui.horizontal(|ui| {
                ui.label(theme::small_label("Kleur"));
                let mut rgb = [c.r, c.g, c.b];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    *c = Rgb::new(rgb[0], rgb[1], rgb[2]);
                }
            });
        } else {
            *value = None;
        }
    }
    if colors.hit.is_some() {
        ui.add(egui::Slider::new(&mut colors.hit_ms, 30..=500).suffix(" ms")).on_hover_text("Hoe vroeg de overgang naar de tweede kleur begint");
    }
    before != *colors
}

/// Groep rijen met een klein kopje en een haarlijn, zonder kaart.
pub(super) fn group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(title).size(12.5).family(theme::semibold()).color(theme::TEXT()));
    ui.add_space(2.0);
    theme::hairline(ui);
    ui.add_space(4.0);
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(20.0);
}

/// Overzicht van alle sneltoetsen.
fn shortcuts(ui: &mut egui::Ui, play: bool) {
    let key_row = |ui: &mut egui::Ui, keys: &str, what: &str| {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.label(RichText::new(what).color(theme::TEXT()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::Frame::new().fill(theme::PANEL()).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                    ui.label(RichText::new(keys).monospace().size(12.5).color(theme::MUTED()));
                });
            });
        });
    };
    group(ui, "Muziek luisteren", |ui| {
        key_row(ui, "Spatie", "Afspelen / pauze");
        key_row(ui, "← / →", "5 seconden terug / vooruit");
        key_row(ui, "Ctrl + ← / →", "Vorig / volgend liedje");
        key_row(ui, "Enter", "Het gekozen liedje afspelen");
        key_row(ui, "Ctrl of Shift + klik", "Meer liedjes kiezen");
    });
    group(ui, "Op de Launchpad zelf", |ui| {
        key_row(ui, "▲ / ▼", "Harder / zachter");
        key_row(ui, "◀ / ▶", "Vorig / volgend liedje");
        key_row(ui, "Vijfde knop", "Afspelen / pauze");
    });
    group(ui, "Covers en projecten", |ui| {
        key_row(ui, "F2", "Naam wijzigen van wat je aanwijst");
        key_row(ui, "Ctrl + klik", "Meer covers kiezen");
        key_row(ui, "Delete", "Gekozen covers verwijderen");
        key_row(ui, "Slepen", "Naar een map of lijst links");
    });
    if play {
        group(ui, "Spelen", |ui| {
            key_row(ui, "Spatie", "Start / pauze");
            key_row(ui, "R", "Opnieuw beginnen");
            key_row(ui, "Esc", "Stoppen");
            key_row(ui, "F1 – F4", "Modus kiezen");
            key_row(ui, "Letters", "Pad tikken (zonder Launchpad)");
        });
    }
    group(ui, "Podium", |ui| {
        key_row(ui, "Page Up / Down", "Vorige / volgende cover uit dezelfde map");
        key_row(ui, "Spatie", "Opnieuw beginnen");
        key_row(ui, "Shift + ↑ / ↓", "Lichten feller / zwakker");
        key_row(ui, "F11", "Volledig scherm");
        key_row(ui, "Esc", "Terug");
    });
    group(ui, "Venster", |ui| {
        key_row(ui, "Ctrl + K", "Snel zoeken, vanaf elk scherm");
        key_row(ui, "F1", "Dit overzicht");
        key_row(ui, "Ctrl + M", "Geluid uit of aan");
        key_row(ui, "Ctrl + ↑ / ↓", "Harder / zachter");
        key_row(ui, "Ctrl + B", "Browserkolom links in- of uitklappen");
        key_row(ui, "Rand slepen", "Browserkolom breder of smaller (dubbelklik = standaard)");
    });
    group(ui, "Studio", |ui| {
        key_row(ui, "Ctrl + Shift + S", "Verder in een kopie van deze cover");
        key_row(ui, "Ctrl + Z / Y", "Ongedaan maken / opnieuw");
        key_row(ui, "Ctrl + C / V", "Stijl kopiëren / plakken");
        key_row(ui, "Ctrl + A", "Alle pads op de pagina");
        key_row(ui, "Delete", "Effect van gekozen pads weg");
        key_row(ui, "Ctrl + klik", "Meer pads kiezen");
        key_row(ui, "Slepen", "Preset of stijl naar een pad");
    });
}

/// Testgeluid: drie zachte tonen omhoog (stereo).
fn test_tone(rate: u32) -> Vec<f32> {
    let rate = rate as f32;
    let note = (rate * 0.22) as usize;
    let mut out = Vec::with_capacity(note * 6);
    for hz in [523.25f32, 659.25, 783.99] {
        for i in 0..note {
            let t = i as f32 / rate;
            // Kort aanzwellen en uitsterven: geen tikken tussen de tonen.
            let env = (t * 200.0).min(1.0) * (1.0 - i as f32 / note as f32);
            let s = (t * hz * std::f32::consts::TAU).sin() * env * 0.3;
            out.extend([s, s]);
        }
    }
    out
}

impl App {
    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        // De categorieën staan in de browser links; hier alleen de inhoud, in een rustige kolom.
        let page = self.settings_page;
        theme::toolbar(ui, page.name(), "", |_| {});
        ui.add_space(14.0);
        let w = ui.available_width().min(680.0);
        egui::ScrollArea::vertical().id_salt(("settings", page as u8)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(w);
            match page {
                SettingsPage::Launchpad => self.launchpad_settings(ui),
                SettingsPage::Buttons => self.button_settings(ui),
                SettingsPage::Play => self.game_settings(ui),
                SettingsPage::Layout => self.layout_settings(ui),
                SettingsPage::Light => self.light_settings(ui),
                SettingsPage::Sound => self.audio_settings(ui),
                SettingsPage::Look => self.look_settings(ui),
                SettingsPage::Keys => shortcuts(ui, self.cfg.play_tab),
                SettingsPage::Extras => self.extras_settings(ui),
                SettingsPage::Backup => self.backup_settings(ui),
                SettingsPage::Data => self.storage_settings(ui),
                SettingsPage::Ai => self.ai_settings(ui),
            }
        });
    }

    fn launchpad_settings(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        group(ui, "Verbinding", |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                let st = self.status.state;
                match (&self.status.device, st) {
                    (Some(c), LinkState::Ready) => {
                        theme::dot_label(ui, theme::GOOD, format!("{} klaar: lampjes en knoppen werken", c.model.name()));
                    }
                    (Some(_), LinkState::Testing | LinkState::Unverified | LinkState::Initializing) => {
                        theme::dot_label(ui, theme::ACCENT(), st.label());
                        theme::info(ui, &self.status.message);
                    }
                    (Some(_), LinkState::LightsOnly | LinkState::InUse | LinkState::Interrupted) => {
                        theme::dot_label(ui, theme::WARN, st.label());
                        theme::info(ui, &self.status.message);
                    }
                    _ => {
                        theme::dot_label(ui, theme::WARN, "Geen Launchpad gevonden");
                        theme::info(ui, "Sluit hem aan via USB; hij wordt vanzelf herkend. Reageert hij niet? Sluit Ableton en andere muziekprogramma's: Windows laat maar één programma tegelijk een MIDI-poort gebruiken.");
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::button(ui, icon::SYNC, "Zoeken").clicked() {
                        self.device.rescan();
                    }
                });
            });
            ui.horizontal(|ui| {
                if theme::button(ui, icon::EYE, "Test lampjes").clicked() {
                    self.test_lights_until = now + 3.0;
                }
                if theme::button(ui, icon::KEYBOARD, "Test tekst").clicked() {
                    self.device.scroll_text("PadPlay", Rgb::new(52, 211, 153), false, 6);
                }
            });
        });
        group(ui, "Apparaat", |ui| {
            row(ui, "Helderheid", "Voor de hele app; op het Podium kun je het apart bijstellen", |ui| {
                ui.add(egui::Slider::new(&mut self.cfg.brightness, 0.1..=1.0).show_value(false));
            });
            row(ui, "Kleuren", "Hoe fel de lampjes zijn. Precies: de kleuren zoals ze gemaakt zijn. Bij een keuze zie je ze even op je Launchpad", |ui| {
                let names: Vec<&str> = LedColor::ALL.iter().map(|c| c.name()).collect();
                let cur = LedColor::ALL.iter().position(|c| *c == self.cfg.led_color).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.led_color = LedColor::ALL[i];
                    self.test_lights_until = now + 5.0;
                }
            });
            let mut pref = self.cfg.preferred_model;
            row(ui, "Model", "Normaal automatisch herkend", |ui| {
                egui::ComboBox::from_id_salt("model").width(200.0).selected_text(pref.map(|m| m.name()).unwrap_or("Automatisch")).show_ui(ui, |ui| {
                    ui.selectable_value(&mut pref, None, "Automatisch");
                    for m in Model::ALL {
                        ui.selectable_value(&mut pref, Some(m), m.name());
                    }
                });
            });
            if pref != self.cfg.preferred_model {
                self.cfg.preferred_model = pref;
                self.device.set_preferred_model(pref);
            }
            let mut manual = self.cfg.manual_ports.is_some();
            switch(ui, "MIDI-poorten zelf kiezen", "Alleen nodig als automatisch niet werkt", &mut manual);
            if manual != self.cfg.manual_ports.is_some() {
                if manual {
                    let out = self.status.device.as_ref().map(|c| c.out_name.clone()).or_else(|| self.status.outputs.first().cloned()).unwrap_or_default();
                    let ins = self.status.device.as_ref().map(|c| c.in_names.clone()).unwrap_or_default();
                    self.cfg.manual_ports = Some(ManualPorts { out_name: out, in_names: ins, model: self.cfg.preferred_model });
                } else {
                    self.cfg.manual_ports = None;
                }
                self.device.set_manual(self.cfg.manual_ports.clone());
            }
            if let Some(mp) = &mut self.cfg.manual_ports {
                let mut changed = false;
                let outputs = self.status.outputs.clone();
                row(ui, "Uitgang", "", |ui| {
                    egui::ComboBox::from_id_salt("out").width(200.0).selected_text(if mp.out_name.is_empty() { "kies…" } else { &mp.out_name }).show_ui(ui, |ui| {
                        for o in &outputs {
                            if ui.selectable_label(mp.out_name == *o, o).clicked() {
                                mp.out_name = o.clone();
                                changed = true;
                            }
                        }
                    });
                });
                for i in &self.status.inputs {
                    let mut on = mp.in_names.contains(i);
                    row(ui, &format!("Ingang · {i}"), "", |ui| {
                        if theme::toggle(ui, &mut on).changed() {
                            if on {
                                mp.in_names.push(i.clone());
                            } else {
                                mp.in_names.retain(|x| x != i);
                            }
                            changed = true;
                        }
                    });
                }
                if mp.model != self.cfg.preferred_model {
                    mp.model = self.cfg.preferred_model;
                    changed = true;
                }
                if changed {
                    self.device.set_manual(Some(mp.clone()));
                }
            }
        });
    }

    fn audio_settings(&mut self, ui: &mut egui::Ui) {
        let mut dev = self.cfg.audio_device.clone();
        let mut buffer = self.cfg.audio_buffer;
        let mut refresh = false;
        let mut test = false;
        group(ui, "Uitgang", |ui| {
            if let Some(e) = &self.audio_error {
                theme::dot_label(ui, theme::BAD, e.clone());
            }
            let devices = self.audio_devices.clone();
            row(ui, "Apparaat", "", |ui| {
                if theme::icon_button(ui, icon::SYNC, "Lijst vernieuwen").clicked() {
                    refresh = true;
                }
                egui::ComboBox::from_id_salt("audio_dev").width(240.0).selected_text(dev.clone().unwrap_or_else(|| "Standaard".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut dev, None, "Standaard");
                    for d in &devices {
                        ui.selectable_value(&mut dev, Some(d.clone()), d);
                    }
                });
            });
            row(ui, "Volume", "", |ui| {
                self.volume_control(ui, false);
            });
            let info = self.game.audio.as_ref().map(|a| format!("{} · {} Hz · {:.0} ms", a.device_name, a.sample_rate, a.output_latency() * 1000.0)).unwrap_or_default();
            row(ui, "Testgeluid", &info, |ui| {
                if theme::icon_button(ui, icon::PLAY, "Afspelen").clicked() {
                    test = true;
                }
            });
            row(
                ui,
                "Buffer",
                "Kleiner = minder vertraging, maar meer kans op krakend geluid. Standaard laat het apparaat kiezen. Een apparaat dat de keuze weigert, valt terug op de standaard.",
                |ui| {
                    egui::ComboBox::from_id_salt("audio_buffer").width(160.0).selected_text(buffer_label(buffer)).show_ui(ui, |ui| {
                        for choice in BUFFER_CHOICES {
                            ui.selectable_value(&mut buffer, choice, buffer_label(choice));
                        }
                    });
                },
            );
            if let Some(a) = &self.game.audio {
                let in_use = match a.buffer_frames {
                    Some(n) => format!("In gebruik: {n} frames ({:.1} ms bij {} Hz)", n as f64 * 1000.0 / a.sample_rate as f64, a.sample_rate),
                    None => "In gebruik: standaardbuffer van het apparaat".to_string(),
                };
                ui.label(theme::small_label(in_use));
                if let Some(note) = &a.buffer_note {
                    theme::dot_label(ui, theme::WARN, note.clone());
                }
            }
        });
        theme::fold(ui, "timing", "Vertraging meten", "", false, |ui| {
            let t = &self.timing;
            let mut clear = false;
            row(
                ui,
                "Druk → verwerkt (gem. / max)",
                "Van het binnenkomen van de knop (MIDI) tot PadPlay hem verwerkt heeft; klank en licht zijn dan ingepland. Alleen drukken op de echte Launchpad buiten de Studio en de projectspeler.",
                |ui| {
                    ui.label(theme::dim(t.handled.summary().unwrap_or_else(|| "nog geen drukken".into())));
                },
            );
            row(ui, "Druk → lichtbeeld klaar (gem. / max)", "Van het binnenkomen van de knop tot het nieuwe lichtbeeld klaarstaat om naar de Launchpad te gaan.", |ui| {
                ui.label(theme::dim(t.light.summary().unwrap_or_else(|| "nog geen drukken".into())));
            });
            row(ui, "Uitgangsvertraging geluid", "Wat de geluidskaart zelf aangeeft", |ui| {
                ui.label(theme::dim(self.game.audio.as_ref().map(|a| format!("{:.1} ms", a.output_latency() * 1000.0)).unwrap_or_else(|| "geen geluid".into())));
            });
            ui.horizontal(|ui| {
                ui.label(theme::small_label("Gemeten binnen PadPlay. De USB-verbinding, de Launchpad en de geluidskaart komen er nog bij; dat is niet gemeten."));
                if theme::icon_button(ui, icon::RESTART, "Metingen wissen").clicked() {
                    clear = true;
                }
            });
            if clear {
                self.timing.reset();
            }
        });
        if refresh {
            self.audio_devices = output_device_names();
        }
        if dev != self.cfg.audio_device || buffer != self.cfg.audio_buffer {
            self.cfg.audio_device = dev;
            self.cfg.audio_buffer = buffer;
            self.restart_audio();
        }
        if test {
            if let Some(a) = &self.game.audio {
                let tone = std::sync::Arc::new(test_tone(a.sample_rate));
                let frames = tone.len() / 2;
                a.play_buffer(tone, PlayOpts { choke: Some(GROUP_LISTEN), ..PlayOpts::one_shot(SLOT_NONE, 0, frames, GROUP_LISTEN) });
            } else {
                self.toast_bad("Geen geluidsuitgang gevonden");
            }
        }
    }

    fn restart_audio(&mut self) {
        self.audio_job = None;
        let old_rate = self.game.audio_rate();
        self.game.set_audio(None);
        let r = AudioEngine::start_with(self.cfg.audio_device.as_deref(), self.cfg.audio_buffer).map_err(|e| e.to_string());
        self.install_audio(r, old_rate, "Geluidsuitgang gewisseld");
    }

    /// Koptelefoon ingestoken, geluidskaart eruit, of Windows koos een andere uitgang: het geluid gaat
    /// vanzelf verder op wat er wel is. Het zoeken gebeurt op de achtergrond.
    pub(super) fn audio_tick(&mut self, now: f64) {
        if let Some(a) = &self.game.audio {
            a.tidy();
        }
        if let Some(rx) = &self.audio_job {
            match rx.try_recv() {
                Ok(Some(r)) => {
                    self.audio_job = None;
                    if let Ok(a) = &r {
                        let text = format!("Geluid gaat verder via {}", a.device_name);
                        let old_rate = self.game.audio_rate();
                        self.game.set_audio(None);
                        self.install_audio(r, old_rate, &text);
                        self.audio_devices = output_device_names();
                    } else if self.game.audio.as_ref().is_some_and(|a| a.lost()) {
                        self.game.set_audio(None);
                        self.audio_error = r.err().map(|e| format!("Geen geluid: {e}"));
                        self.toast_bad("De geluidsuitgang is weg. PadPlay blijft zoeken");
                    }
                }
                Ok(None) => self.audio_job = None,
                Err(crossbeam_channel::TryRecvError::Disconnected) => self.audio_job = None,
                Err(crossbeam_channel::TryRecvError::Empty) => {}
            }
            return;
        }
        let gone = self.game.audio.as_ref().is_none_or(|a| a.lost());
        // De gekozen uitgang was er niet: zodra hij er weer is, daarnaartoe.
        let wanted = self.cfg.audio_device.clone();
        let elsewhere = wanted.as_ref().is_some_and(|w| self.game.audio.as_ref().is_some_and(|a| a.device_name != *w));
        if !(gone || elsewhere) || now < self.audio_retry {
            return;
        }
        self.audio_retry = now + 4.0;
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (buffer, ctx) = (self.cfg.audio_buffer, self.ctx.clone());
        std::thread::spawn(move || {
            let here = gone || wanted.as_ref().is_some_and(|w| output_device_names().contains(w));
            let _ = tx.send(here.then(|| AudioEngine::start_with(wanted.as_deref(), buffer).map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
        self.audio_job = Some(rx);
    }

    fn install_audio(&mut self, engine: Result<AudioEngine, String>, old_rate: u32, done: &str) {
        match engine {
            Ok(a) => {
                a.set_volume(self.cfg.loudness());
                self.volume_sent = f32::NAN;
                let new_rate = a.sample_rate;
                let note = a.buffer_note.clone();
                self.game.set_audio(Some(a));
                self.player_audio_changed();
                self.deck.sources.clear();
                self.samples_reload();
                self.looper_reload();
                self.perform_reset();
                self.audio_error = None;
                if new_rate != old_rate {
                    self.reload_current();
                }
                match note {
                    Some(n) => self.toast_info(n),
                    None => self.toast_good(done),
                }
            }
            Err(e) => {
                self.audio_error = Some(format!("Geen geluid: {e}"));
            }
        }
    }

    fn game_settings(&mut self, ui: &mut egui::Ui) {
        group(ui, "Hulp op de Launchpad", |ui| {
            let gs = &mut self.cfg.game;
            switch(
                ui,
                "Aanwijzingen op de Launchpad",
                "Alleen de pad die eraan komt licht op, steeds feller: druk als hij het felst is (ook bij Volg de stip en Ritme). Uit = alleen op het scherm",
                &mut gs.pad_hints,
            );
            ui.add_enabled_ui(gs.pad_hints, |ui| {
                row(ui, "Stijl", "Donker → licht: druk als de pad op zijn felst is", |ui| {
                    let names: Vec<&str> = HintStyle::ALL.iter().map(|h| h.name()).collect();
                    let cur = HintStyle::ALL.iter().position(|h| *h == gs.hint_style).unwrap_or(0);
                    if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                        gs.hint_style = HintStyle::ALL[i];
                    }
                });
                switch(ui, "Pad daarna zwak tonen", "Op het scherm, en op de Launchpad als de indeling daar aan staat", &mut gs.show_next_next);
            });
            switch(ui, "Indeling op de Launchpad", "Alle pads met een stukje zwak laten branden. Uit = een lege Launchpad: alleen pads met een eigen kleur en je lichteffecten", &mut gs.device_layout);
            switch(
                ui,
                "Automatische randversiering",
                "VU-meter en kloppend logo op de Launchpad tijdens het spelen. Je eigen randlicht uit de Studio brandt altijd, ook als dit uit staat",
                &mut gs.edge_lights,
            );
            switch(ui, "Fout = kort rood", "", &mut gs.show_wrong);
            switch(ui, "Automatisch naar de juiste pagina", "", &mut gs.auto_page);
            switch(ui, "Vasthouden = doorspelen", "Houd een pad ingedrukt en het liedje speelt vanzelf door tot je loslaat (ook bij Vrij spelen)", &mut gs.hold_to_play);
            switch(ui, "Snel herhalen", "Nog een keer op de pad van het vorige stukje speelt dat stukje opnieuw, zonder fout", &mut gs.retrigger);
        });
        group(ui, "Kleuren van de aanwijzing", |ui| {
            guide_color_settings(ui, &mut self.cfg.game.guide_colors);
        });
        group(ui, "Timing", |ui| {
            let gs = &mut self.cfg.game;
            row(ui, "Correctie", "Steeds 'te laat'? Hoger. Te vroeg? Lager.", |ui| {
                ui.add(egui::Slider::new(&mut gs.offset_ms, -200.0..=200.0).suffix(" ms"));
            });
            row(ui, "Ruimte voor fouten", "", |ui| {
                ui.add(egui::Slider::new(&mut gs.leniency, 0.6..=2.0).custom_formatter(|v, _| format!("{v:.1}×")));
            });
            row(ui, "Aftellen in Ritme", "", |ui| {
                ui.add(egui::Slider::new(&mut gs.lead_in, 0.0..=5.0).suffix(" s"));
            });
            if let Some(ms) = self.game.stats.mean_offset_ms() {
                row(ui, &format!("Laatste spel: {ms:+.0} ms"), "", |ui| {
                    if theme::button(ui, icon::CHECK, "Gebruiken").clicked() {
                        self.cfg.game.offset_ms = (self.cfg.game.offset_ms + ms).clamp(-200.0, 200.0);
                    }
                });
            }
        });
        group(ui, "Verder", |ui| {
            switch(ui, "Daarna het volgende liedje", "", &mut self.cfg.auto_next);
            switch(ui, "Titel en score als lopende tekst", "Op de Launchpad", &mut self.cfg.scroll_title);
            switch(ui, "Lettertoetsen tikken de pad", "Spelen zonder Launchpad", &mut self.cfg.keyboard_pads);
        });
    }

    /// Indeling van de pads: hoe de stukjes over de grid worden verdeeld.
    fn layout_settings(&mut self, ui: &mut egui::Ui) {
        let mut regen = false;
        group(ui, "Automatische indeling", |ui| {
            for style in LayoutStyle::ALL {
                let on = self.cfg.layout_style == style;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
                let p = ui.painter();
                let fill = if on {
                    theme::PANEL()
                } else if resp.hovered() {
                    theme::HOVER()
                } else {
                    egui::Color32::TRANSPARENT
                };
                p.rect_filled(rect, egui::CornerRadius::same(10), fill);
                let dot = rect.left_center() + egui::vec2(18.0, 0.0);
                p.circle_stroke(dot, 7.0, egui::Stroke::new(1.5, if on { theme::ACCENT() } else { theme::FAINT() }));
                if on {
                    p.circle_filled(dot, 3.5, theme::ACCENT());
                }
                let font = if on { egui::FontId::new(14.0, theme::semibold()) } else { egui::FontId::proportional(14.0) };
                p.text(rect.left_center() + egui::vec2(36.0, 0.0), egui::Align2::LEFT_CENTER, style.name(), font, theme::TEXT());
                if resp.on_hover_text(style.description()).clicked() && !on {
                    self.cfg.layout_style = style;
                    regen = true;
                }
            }
        });
        if regen {
            // Opnieuw indelen met de nieuwe stijl (eigen versies blijven staan).
            self.set_difficulty(self.cfg.difficulty);
            self.toast_good(format!("Indeling: {}", self.cfg.layout_style.name()));
        }
    }

    /// Wat de knoppen boven en rechts van de Launchpad doen.
    fn button_settings(&mut self, ui: &mut egui::Ui) {
        let id = ui.scope_id().with("buttons_jam");
        let mut jam = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        group(ui, "Indeling", |ui| {
            let current = (0..ButtonMap::PRESETS.len()).find(|i| ButtonMap::preset(*i) == self.cfg.buttons);
            let mut names: Vec<&str> = ButtonMap::PRESETS.to_vec();
            if current.is_none() {
                names.push("Eigen");
            }
            let sel = current.unwrap_or(names.len() - 1);
            row(ui, "Voorinstelling", "", |ui| {
                if let Some(i) = theme::segmented(ui, &names, sel, &[])
                    && i < ButtonMap::PRESETS.len()
                {
                    self.cfg.buttons = ButtonMap::preset(i);
                }
            });
            row(ui, "Voor", "Vrij spelen kan een eigen indeling hebben, zodat je daar kunt loopen", |ui| {
                if let Some(i) = theme::segmented(ui, &["Speelmodi", "Vrij spelen"], jam as usize, &[]) {
                    jam = i == 1;
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(id, jam));
        let choices = ButtonAction::choices();
        let edit = |ui: &mut egui::Ui, slots: &mut [ButtonAction; 8], salt: &str| {
            for (i, a) in slots.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 10.0, theme::DEVICE());
                    ui.painter().circle_filled(r.center(), 6.0, if *a == ButtonAction::None { theme::DEVICE_SIDE } else { theme::led(a.color()) });
                    ui.label(theme::dim(format!("{}", i + 1)));
                    egui::ComboBox::from_id_salt((salt, i)).width(ui.available_width() - 8.0).selected_text(a.name()).show_ui(ui, |ui| {
                        for c in &choices {
                            ui.selectable_value(a, *c, c.name());
                        }
                    });
                });
            }
        };
        let b = &mut self.cfg.buttons;
        let half = (ui.available_width() - 16.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(half);
                group(ui, "Bovenrij", |ui| edit(ui, if jam { &mut b.jam_top } else { &mut b.play_top }, if jam { "jt" } else { "pt" }));
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(half);
                group(ui, "Rechterkolom", |ui| edit(ui, if jam { &mut b.jam_right } else { &mut b.play_right }, if jam { "jr" } else { "pr" }));
            });
        });
    }

    fn light_settings(&mut self, ui: &mut egui::Ui) {
        let mut idle = self.cfg.idle;
        if self.cfg.play_tab {
            group(ui, "Lichtshow bij Spelen", |ui| {
                let s = &mut self.cfg.show;
                row(ui, "Hoeveelheid", "Hoe druk de automatische lichtshow is", |ui| {
                    ui.add(egui::Slider::new(&mut s.intensity, 0.0..=1.0).show_value(false));
                });
                switch(ui, "Effect bij elke druk", "", &mut s.press_effects);
                switch(ui, "Achtergrondgloed", "Zacht, in de kleur van het deel", &mut s.background);
                switch(ui, "VU-meter rechts", "", &mut s.vu_meter);
                switch(ui, "Logo op de maat", "", &mut s.logo_pulse);
            });
        }
        group(ui, "Als je niet speelt", |ui| {
            switch(ui, "Muziekbalken", "Bewegen mee met het liedje uit de balk onderaan, in de kleur van het hoesje", &mut self.cfg.music_lights);
            row(ui, "Rustige animatie", "Wat de Launchpad laat zien als er niets speelt", |ui| {
                egui::ComboBox::from_id_salt("idle").width(180.0).selected_text(idle.name()).show_ui(ui, |ui| {
                    for s in IdleStyle::ALL {
                        ui.selectable_value(&mut idle, s, s.name());
                    }
                });
            });
        });
        self.cfg.idle = idle;
    }

    fn look_settings(&mut self, ui: &mut egui::Ui) {
        group(ui, "Thema", |ui| {
            row(ui, "Thema", "Systeem = zoals Windows", |ui| {
                let names: Vec<&str> = ThemeMode::ALL.iter().map(|t| t.name()).collect();
                let cur = ThemeMode::ALL.iter().position(|t| *t == self.cfg.theme).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.theme = ThemeMode::ALL[i];
                }
            });
            row(ui, "Grootte van de interface", "Kleiner voor een laptopscherm, groter voor een groot scherm", |ui| {
                let opts = [("85%", 0.85f32), ("100%", 1.0), ("115%", 1.15), ("130%", 1.3)];
                let names: Vec<&str> = opts.iter().map(|o| o.0).collect();
                let cur = opts.iter().position(|o| (o.1 - self.cfg.ui_scale).abs() < 0.01).unwrap_or(1);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.ui_scale = opts[i].1;
                }
            });
        });
        group(ui, "Bibliotheek", |ui| {
            switch(ui, "Hoesjes tonen", "", &mut self.cfg.show_covers);
            switch(ui, "Als raster met hoesjes", "Uit = als lijst", &mut self.cfg.library_grid);
        });
        group(ui, "Onderdelen", |ui| {
            switch(ui, "Spelen", "Het onderdeel met speelmodi, scores en aanwijzingen in de bovenbalk tonen", &mut self.cfg.play_tab);
            switch(ui, "Looper", "Het onderdeel om zelf beats, melodieën en mixen te maken in de bovenbalk tonen", &mut self.cfg.looper_tab);
        });
    }
}
