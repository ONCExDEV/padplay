//! Instellingen: Launchpad, geluid, spel en lichten.

use super::{App, theme};
use crate::audio::{AudioEngine, engine::output_device_names};
use crate::device::{ManualPorts, Model, Rgb};
use eframe::egui::{self, RichText};

impl App {
    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.columns(2, |cols| {
                self.launchpad_settings(&mut cols[0]);
                cols[0].add_space(10.0);
                self.light_settings(&mut cols[0]);
                self.audio_settings(&mut cols[1]);
                cols[1].add_space(10.0);
                self.game_settings(&mut cols[1]);
                cols[1].add_space(10.0);
                self.data_settings(&mut cols[1]);
            });
        });
    }

    fn launchpad_settings(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("🎹  Launchpad").size(18.0).strong());
            match &self.status.connected {
                Some(c) => {
                    ui.label(RichText::new(format!("✔ {} verbonden", c.model.name())).color(theme::GOOD));
                    ui.label(theme::small_label(format!("Uit: {}  ·  In: {}", c.out_name, c.in_names.join(", "))));
                }
                None => {
                    ui.label(RichText::new("Geen Launchpad gevonden").color(theme::WARN));
                    ui.label(theme::small_label("Steek hem in via USB – hij wordt vanzelf herkend. Je kunt intussen met de muis spelen."));
                }
            }
            if !self.status.message.is_empty() {
                ui.label(theme::small_label(&self.status.message));
            }
            ui.horizontal(|ui| {
                if ui.button("⟳ Opnieuw zoeken").clicked() {
                    self.device.rescan();
                }
                if ui.button("🌈 Test lampjes").on_hover_text("3 seconden regenboog over alle lampjes").clicked() {
                    self.test_lights_until = now + 3.0;
                }
                if ui.button("🔤 Test tekst").clicked() {
                    self.device.scroll_text("PadPlay", Rgb::PINK, false, 6);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Helderheid:");
                if ui.add(egui::Slider::new(&mut self.cfg.brightness, 0.1..=1.0).show_value(false)).changed() {
                    self.device.set_brightness(self.cfg.brightness);
                }
                ui.label(theme::small_label("(Mini MK3 / X)"));
            });
            ui.separator();
            ui.label(RichText::new("Model").strong());
            let mut pref = self.cfg.preferred_model;
            egui::ComboBox::from_id_salt("model")
                .selected_text(pref.map(|m| m.name()).unwrap_or("Automatisch herkennen"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut pref, None, "Automatisch herkennen");
                    for m in Model::ALL {
                        ui.selectable_value(&mut pref, Some(m), m.name());
                    }
                });
            if pref != self.cfg.preferred_model {
                self.cfg.preferred_model = pref;
                self.device.set_preferred_model(pref);
            }
            ui.separator();
            let mut manual = self.cfg.manual_ports.is_some();
            if ui.checkbox(&mut manual, "MIDI-poorten zelf kiezen (alleen als automatisch niet werkt)").changed() {
                if manual {
                    let out = self.status.connected.as_ref().map(|c| c.out_name.clone()).or_else(|| self.status.outputs.first().cloned()).unwrap_or_default();
                    let ins = self.status.connected.as_ref().map(|c| c.in_names.clone()).unwrap_or_default();
                    self.cfg.manual_ports = Some(ManualPorts { out_name: out, in_names: ins, model: self.cfg.preferred_model });
                } else {
                    self.cfg.manual_ports = None;
                }
                self.device.set_manual(self.cfg.manual_ports.clone());
            }
            if let Some(mp) = &mut self.cfg.manual_ports {
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label("Uitgang:");
                    egui::ComboBox::from_id_salt("out").selected_text(if mp.out_name.is_empty() { "kies…" } else { &mp.out_name }).show_ui(ui, |ui| {
                        for o in &self.status.outputs {
                            if ui.selectable_label(mp.out_name == *o, o).clicked() {
                                mp.out_name = o.clone();
                                changed = true;
                            }
                        }
                    });
                });
                ui.label("Ingangen:");
                for i in &self.status.inputs {
                    let mut on = mp.in_names.contains(i);
                    if ui.checkbox(&mut on, i).changed() {
                        if on {
                            mp.in_names.push(i.clone());
                        } else {
                            mp.in_names.retain(|x| x != i);
                        }
                        changed = true;
                    }
                }
                if mp.model != self.cfg.preferred_model {
                    mp.model = self.cfg.preferred_model;
                    changed = true;
                }
                if changed {
                    self.device.set_manual(Some(mp.clone()));
                }
            }
            ui.collapsing("Alle MIDI-poorten", |ui| {
                ui.label(theme::small_label(format!("Uitgangen: {}", self.status.outputs.join(" · "))));
                ui.label(theme::small_label(format!("Ingangen: {}", self.status.inputs.join(" · "))));
            });
            ui.label(theme::small_label(
                "Tip: sluit Ableton/andere muziekprogramma's als de Launchpad niet reageert – Windows laat maar één programma tegelijk bij een MIDI-poort.",
            ));
        });
    }

    fn audio_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("🔊  Geluid").size(18.0).strong());
            if let Some(e) = &self.audio_error {
                ui.label(RichText::new(e).color(theme::BAD));
            }
            let mut dev = self.cfg.audio_device.clone();
            ui.horizontal(|ui| {
                ui.label("Uitgang:");
                egui::ComboBox::from_id_salt("audio_dev").selected_text(dev.clone().unwrap_or_else(|| "Standaard".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut dev, None, "Standaard");
                    for d in &self.audio_devices {
                        ui.selectable_value(&mut dev, Some(d.clone()), d);
                    }
                });
                if ui.small_button("⟳").on_hover_text("Lijst vernieuwen").clicked() {
                    self.audio_devices = output_device_names();
                }
            });
            if dev != self.cfg.audio_device {
                self.cfg.audio_device = dev;
                self.restart_audio();
            }
            ui.horizontal(|ui| {
                ui.label("Volume:");
                if ui.add(egui::Slider::new(&mut self.cfg.volume, 0.0..=1.0).show_value(false)).changed()
                    && let Some(a) = &self.game.audio {
                        a.set_volume(self.cfg.volume);
                    }
            });
            if let Some(a) = &self.game.audio {
                ui.label(theme::small_label(format!(
                    "{} · {} Hz · vertraging ≈ {:.0} ms",
                    a.device_name,
                    a.sample_rate,
                    a.output_latency() * 1000.0
                )));
            }
            if ui.button("🔈 Testgeluid").clicked() {
                if let (Some(a), Some(s)) = (&self.game.audio, &self.game.song) {
                    let st = s.analysis.bars.get(s.analysis.bars.len() / 3).copied().unwrap_or(0.0);
                    a.play_seconds(st, st + 2.0, true);
                } else {
                    self.toast("Laad eerst een liedje om geluid te testen", theme::WARN);
                }
            }
        });
    }

    fn restart_audio(&mut self) {
        let old_rate = self.game.audio_rate();
        self.game.set_audio(None);
        match AudioEngine::start(self.cfg.audio_device.as_deref()) {
            Ok(a) => {
                a.set_volume(self.cfg.volume);
                let new_rate = a.sample_rate;
                self.game.set_audio(Some(a));
                self.audio_error = None;
                if new_rate != old_rate {
                    self.reload_current();
                }
                self.toast("Geluidsuitgang gewisseld", theme::GOOD);
            }
            Err(e) => {
                self.audio_error = Some(format!("Geen geluid: {e}"));
            }
        }
    }

    fn game_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("🎮  Spel").size(18.0).strong());
            let gs = &mut self.cfg.game;
            ui.horizontal(|ui| {
                ui.label("Timing-correctie:");
                ui.add(egui::Slider::new(&mut gs.offset_ms, -200.0..=200.0).suffix(" ms"));
            });
            ui.label(theme::small_label("Voelt het alsof je steeds te laat 'mis' krijgt? Zet dit hoger. Te vroeg? Lager."));
            ui.horizontal(|ui| {
                ui.label("Ruimte voor fouten:");
                ui.add(egui::Slider::new(&mut gs.leniency, 0.6..=2.0).custom_formatter(|v, _| format!("{v:.1}×")));
            });
            ui.horizontal(|ui| {
                ui.label("Aftellen ritme-modus:");
                ui.add(egui::Slider::new(&mut gs.lead_in, 0.0..=5.0).suffix(" s"));
            });
            ui.checkbox(&mut gs.show_next_next, "Pad daarna ook zwak tonen");
            ui.checkbox(&mut gs.show_wrong, "Verkeerde pad rood laten knipperen");
            ui.checkbox(&mut gs.auto_page, "Automatisch naar de juiste pagina");
            ui.separator();
            ui.checkbox(&mut self.cfg.auto_next, "Na afloop automatisch het volgende liedje");
            ui.checkbox(&mut self.cfg.scroll_title, "Titel en score als lopende tekst over de Launchpad");
            ui.checkbox(&mut self.cfg.keyboard_pads, "Lettertoetsen = tik op de juiste pad (spelen zonder Launchpad)");
            if let Some(ms) = self.game.stats.mean_offset_ms() {
                ui.horizontal(|ui| {
                    ui.label(theme::small_label(format!("Laatste spel: gemiddeld {ms:+.0} ms")));
                    if ui.small_button("Gebruik als correctie").clicked() {
                        self.cfg.game.offset_ms = (self.cfg.game.offset_ms + ms).clamp(-200.0, 200.0);
                    }
                });
            }
        });
    }

    fn light_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("🌈  Lichtshow").size(18.0).strong());
            let s = &mut self.cfg.show;
            ui.horizontal(|ui| {
                ui.label("Hoeveelheid:");
                ui.add(egui::Slider::new(&mut s.intensity, 0.0..=1.0).show_value(false));
            });
            ui.checkbox(&mut s.press_effects, "Effect bij elke druk op een pad");
            ui.checkbox(&mut s.background, "Achtergrondgloed in de kleur van het deel");
            ui.checkbox(&mut s.vu_meter, "VU-meter op de rechterknoppen");
            ui.checkbox(&mut s.logo_pulse, "Logo knippert op de maat");
            ui.label(theme::small_label("Kleuren en effecten per pad pas je aan in de Editor."));
        });
    }

    fn data_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("💾  Gegevens").size(18.0).strong());
            let dir = crate::util::data_dir();
            ui.label(theme::small_label(dir.to_string_lossy()));
            ui.horizontal(|ui| {
                if ui.button("📂 Map openen").clicked() {
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                if ui.button("🗑 Analyse-cache wissen").on_hover_text("Alle liedjes worden opnieuw geanalyseerd (je eigen aanpassingen blijven)").clicked() {
                    let _ = std::fs::remove_dir_all(crate::util::sub_dir("analysis"));
                    for t in self.library.tracks.iter_mut() {
                        t.bpm = None;
                    }
                    self.library.save();
                    self.toast("Analyse-cache gewist", theme::GOOD);
                }
            });
            ui.label(theme::small_label(format!("PadPlay {} · {} liedjes", env!("CARGO_PKG_VERSION"), self.library.tracks.len())));
        });
    }
}
