//! Instellingen: Launchpad, geluid, spel, lichtshow en gegevens.

use super::App;
use super::theme::{self, icon};
use crate::audio::{AudioEngine, engine::output_device_names};
use crate::device::{ManualPorts, Model, Rgb};
use crate::game::{ButtonAction, ButtonMap, IdleStyle};
use crate::song::LayoutStyle;
use eframe::egui::{self, RichText};

/// Eén regel: label (met uitleg) links, bediening rechts.
fn row(ui: &mut egui::Ui, label: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() * 0.5).min(320.0));
            ui.label(RichText::new(label).color(theme::TEXT));
            if !help.is_empty() {
                ui.label(theme::small_label(help));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
    ui.add_space(6.0);
}

impl App {
    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        theme::page_header(ui, "Instellingen", "Wordt automatisch bewaard", |_| {});
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            let col_w = ((w - 16.0) / 2.0).max(360.0);
            if w > 900.0 {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        self.launchpad_settings(ui);
                        ui.add_space(12.0);
                        self.button_settings(ui);
                        ui.add_space(12.0);
                        self.light_settings(ui);
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        self.audio_settings(ui);
                        ui.add_space(12.0);
                        self.game_settings(ui);
                        ui.add_space(12.0);
                        self.layout_settings(ui);
                        ui.add_space(12.0);
                        self.data_settings(ui);
                    });
                });
            } else {
                self.launchpad_settings(ui);
                ui.add_space(12.0);
                self.button_settings(ui);
                ui.add_space(12.0);
                self.layout_settings(ui);
                ui.add_space(12.0);
                self.audio_settings(ui);
                ui.add_space(12.0);
                self.game_settings(ui);
                ui.add_space(12.0);
                self.light_settings(ui);
                ui.add_space(12.0);
                self.data_settings(ui);
            }
        });
    }

    fn launchpad_settings(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        theme::section(ui, "Launchpad", |ui| {
            match &self.status.connected {
                Some(c) => {
                    theme::dot_label(ui, theme::GOOD, format!("{} verbonden", c.model.name()));
                    ui.label(theme::small_label(format!("Uit: {}  ·  In: {}", c.out_name, c.in_names.join(", "))));
                }
                None => {
                    theme::dot_label(ui, theme::WARN, "Geen Launchpad gevonden");
                    ui.label(theme::small_label("Sluit hem aan via USB; hij wordt vanzelf herkend. Tot die tijd speel je met muis of toetsenbord."));
                }
            }
            if !self.status.message.is_empty() {
                ui.label(theme::small_label(&self.status.message));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::button(ui, icon::SYNC, "Opnieuw zoeken").clicked() {
                    self.device.rescan();
                }
                if theme::button(ui, icon::EYE, "Test lampjes").on_hover_text("Drie seconden een kleurverloop over alle lampjes").clicked() {
                    self.test_lights_until = now + 3.0;
                }
                if theme::button(ui, icon::KEYBOARD, "Test tekst").clicked() {
                    self.device.scroll_text("PadPlay", Rgb::PINK, false, 6);
                }
            });
            ui.add_space(10.0);
            row(ui, "Helderheid", "Mini MK3, X en Pro MK3", |ui| {
                if ui.add(egui::Slider::new(&mut self.cfg.brightness, 0.1..=1.0).show_value(false)).changed() {
                    self.device.set_brightness(self.cfg.brightness);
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
            row(ui, "MIDI-poorten zelf kiezen", "Alleen nodig als automatisch niet werkt", |ui| {
                ui.checkbox(&mut manual, "");
            });
            if manual != self.cfg.manual_ports.is_some() {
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
                ui.label(theme::overline("Ingangen"));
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
            ui.collapsing(theme::dim("Alle MIDI-poorten"), |ui| {
                ui.label(theme::small_label(format!("Uitgangen: {}", self.status.outputs.join(" · "))));
                ui.label(theme::small_label(format!("Ingangen: {}", self.status.inputs.join(" · "))));
            });
            ui.label(theme::small_label("Reageert de Launchpad niet? Sluit Ableton en andere muziekprogramma's: Windows laat maar één programma tegelijk een MIDI-poort gebruiken."));
        });
    }

    fn audio_settings(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Geluid", |ui| {
            if let Some(e) = &self.audio_error {
                theme::dot_label(ui, theme::BAD, e.clone());
            }
            let mut dev = self.cfg.audio_device.clone();
            let mut refresh = false;
            let devices = self.audio_devices.clone();
            row(ui, "Uitgang", "", |ui| {
                if theme::icon_button(ui, icon::SYNC, "Lijst vernieuwen").clicked() {
                    refresh = true;
                }
                egui::ComboBox::from_id_salt("audio_dev").width(220.0).selected_text(dev.clone().unwrap_or_else(|| "Standaard".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut dev, None, "Standaard");
                    for d in &devices {
                        ui.selectable_value(&mut dev, Some(d.clone()), d);
                    }
                });
            });
            if refresh {
                self.audio_devices = output_device_names();
            }
            if dev != self.cfg.audio_device {
                self.cfg.audio_device = dev;
                self.restart_audio();
            }
            row(ui, "Volume", "", |ui| {
                if ui.add(egui::Slider::new(&mut self.cfg.volume, 0.0..=1.0).show_value(false)).changed()
                    && let Some(a) = &self.game.audio
                {
                    a.set_volume(self.cfg.volume);
                }
            });
            if let Some(a) = &self.game.audio {
                ui.label(theme::small_label(format!("{} · {} Hz · vertraging ≈ {:.0} ms", a.device_name, a.sample_rate, a.output_latency() * 1000.0)));
            }
            ui.add_space(4.0);
            if theme::button(ui, icon::SPEAKER, "Testgeluid").clicked() {
                if let (Some(a), Some(s)) = (&self.game.audio, &self.game.song) {
                    let st = s.analysis.bars.get(s.analysis.bars.len() / 3).copied().unwrap_or(0.0);
                    a.play_seconds(st, st + 2.0, true);
                } else {
                    self.toast_info("Laad eerst een liedje om het geluid te testen");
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
                self.toast_good("Geluidsuitgang gewisseld");
            }
            Err(e) => {
                self.audio_error = Some(format!("Geen geluid: {e}"));
            }
        }
    }

    fn game_settings(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Spelen", |ui| {
            let gs = &mut self.cfg.game;
            row(ui, "Timing-correctie", "Krijg je steeds 'te laat'? Zet hoger. Te vroeg? Lager.", |ui| {
                ui.add(egui::Slider::new(&mut gs.offset_ms, -200.0..=200.0).suffix(" ms"));
            });
            row(ui, "Ruimte voor fouten", "", |ui| {
                ui.add(egui::Slider::new(&mut gs.leniency, 0.6..=2.0).custom_formatter(|v, _| format!("{v:.1}×")));
            });
            row(ui, "Aftellen in Ritme", "", |ui| {
                ui.add(egui::Slider::new(&mut gs.lead_in, 0.0..=5.0).suffix(" s"));
            });
            ui.checkbox(&mut gs.show_next_next, "De pad daarna ook zwak tonen");
            ui.checkbox(&mut gs.show_wrong, "Verkeerde pad kort rood laten oplichten");
            ui.checkbox(&mut gs.auto_page, "Automatisch naar de juiste pagina");
            ui.checkbox(&mut self.cfg.auto_next, "Na afloop automatisch het volgende liedje");
            ui.checkbox(&mut self.cfg.scroll_title, "Titel en score als lopende tekst op de Launchpad");
            ui.checkbox(&mut self.cfg.keyboard_pads, "Lettertoetsen tikken op de juiste pad");
            if let Some(ms) = self.game.stats.mean_offset_ms() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(theme::small_label(format!("Laatste spel: gemiddeld {ms:+.0} ms")));
                    if ui.small_button("Gebruik als correctie").clicked() {
                        self.cfg.game.offset_ms = (self.cfg.game.offset_ms + ms).clamp(-200.0, 200.0);
                    }
                });
            }
        });
    }

    /// Indeling van de pads: hoe de stukjes over de grid worden verdeeld.
    fn layout_settings(&mut self, ui: &mut egui::Ui) {
        let mut regen = false;
        theme::section(ui, "Indeling van de pads", |ui| {
            ui.label(theme::small_label("Geldt voor liedjes die je niet zelf hebt aangepast in de Studio."));
            ui.add_space(6.0);
            for style in LayoutStyle::ALL {
                let on = self.cfg.layout_style == style;
                let r = ui.horizontal(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
                    let p = ui.painter();
                    let fill = if on { theme::HOVER } else if resp.hovered() { theme::RAISED } else { egui::Color32::TRANSPARENT };
                    p.rect_filled(rect, egui::CornerRadius::same(theme::CARD_RADIUS), fill);
                    let dot = rect.left_center() + egui::vec2(18.0, 0.0);
                    p.circle_stroke(dot, 7.0, egui::Stroke::new(1.5, if on { theme::ACCENT } else { theme::MUTED }));
                    if on {
                        p.circle_filled(dot, 3.5, theme::ACCENT);
                    }
                    let font = if on { egui::FontId::new(14.0, theme::semibold()) } else { egui::FontId::proportional(14.0) };
                    p.text(rect.left_top() + egui::vec2(36.0, 7.0), egui::Align2::LEFT_TOP, style.name(), font, theme::TEXT);
                    p.text(rect.left_top() + egui::vec2(36.0, 26.0), egui::Align2::LEFT_TOP, style.description(), egui::FontId::proportional(12.0), theme::MUTED);
                    resp
                });
                if r.inner.clicked() && !on {
                    self.cfg.layout_style = style;
                    regen = true;
                }
            }
        });
        if regen {
            // Opnieuw indelen met de nieuwe stijl (eigen aanpassingen blijven staan).
            self.set_difficulty(self.cfg.difficulty);
            self.toast_good(format!("Indeling: {}", self.cfg.layout_style.name()));
        }
    }

    /// Wat de knoppen boven en rechts van de Launchpad doen.
    fn button_settings(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Knoppen boven en rechts", |ui| {
            ui.label(theme::small_label("Kies per knop wat hij doet. Jam heeft een eigen indeling, zodat je daar kunt loopen."));
            ui.add_space(6.0);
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
            let id = ui.scope_id().with("buttons_jam");
            let mut jam = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
            if let Some(i) = theme::segmented(ui, &["Speelmodi", "Jam"], jam as usize, &["Speel het liedje, Ritme en Volg de stip", "Vrij spelen en loopen"]) {
                jam = i == 1;
                ui.data_mut(|d| d.insert_temp(id, jam));
            }
            ui.add_space(8.0);
            let choices = ButtonAction::choices();
            let edit = |ui: &mut egui::Ui, label: &str, slots: &mut [ButtonAction; 8], salt: &str| {
                ui.vertical(|ui| {
                    ui.label(theme::overline(label));
                    for (i, a) in slots.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label(format!("{}", i + 1)));
                            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.5, theme::led(a.color()));
                            egui::ComboBox::from_id_salt((salt, i)).width(150.0).selected_text(a.name()).show_ui(ui, |ui| {
                                for c in &choices {
                                    ui.selectable_value(a, *c, c.name());
                                }
                            });
                        });
                    }
                });
            };
            let b = &mut self.cfg.buttons;
            ui.horizontal_top(|ui| {
                if jam {
                    edit(ui, "Bovenrij", &mut b.jam_top, "jt");
                    ui.add_space(16.0);
                    edit(ui, "Rechterkolom", &mut b.jam_right, "jr");
                } else {
                    edit(ui, "Bovenrij", &mut b.play_top, "pt");
                    ui.add_space(16.0);
                    edit(ui, "Rechterkolom", &mut b.play_right, "pr");
                }
            });
            ui.add_space(4.0);
            ui.label(theme::small_label("Tip: zet in Jam vier knoppen op Loop 1–4. Eén druk neemt op, nog een druk speelt af, nog een dempt."));
        });
    }

    fn light_settings(&mut self, ui: &mut egui::Ui) {
        let mut idle = self.cfg.idle;
        theme::section(ui, "Lichtshow", |ui| {
            row(ui, "Als er niets speelt", "Animatie op de Launchpad zonder liedje", |ui| {
                egui::ComboBox::from_id_salt("idle").width(160.0).selected_text(idle.name()).show_ui(ui, |ui| {
                    for s in IdleStyle::ALL {
                        ui.selectable_value(&mut idle, s, s.name());
                    }
                });
            });
            let s = &mut self.cfg.show;
            row(ui, "Hoeveelheid", "Hoe druk de automatische lichtshow is", |ui| {
                ui.add(egui::Slider::new(&mut s.intensity, 0.0..=1.0).show_value(false));
            });
            ui.checkbox(&mut s.press_effects, "Lichteffect bij elke druk op een pad");
            ui.checkbox(&mut s.background, "Zachte achtergrondgloed in de kleur van het deel");
            ui.checkbox(&mut s.vu_meter, "VU-meter op de rechterknoppen");
            ui.checkbox(&mut s.logo_pulse, "Logo knippert op de maat");
            ui.add_space(4.0);
            ui.label(theme::small_label("Het effect per pad stel je in de Studio in."));
        });
        self.cfg.idle = idle;
    }

    fn data_settings(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Gegevens", |ui| {
            let dir = crate::util::data_dir();
            ui.label(theme::small_label(dir.to_string_lossy()));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if theme::button(ui, icon::FOLDER, "Map openen").clicked() {
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                if theme::button(ui, icon::DELETE, "Analyse-cache wissen").on_hover_text("Alle liedjes worden opnieuw geanalyseerd; je eigen aanpassingen blijven").clicked() {
                    let _ = std::fs::remove_dir_all(crate::util::sub_dir("analysis"));
                    for t in self.library.tracks.iter_mut() {
                        t.bpm = None;
                    }
                    self.library.save();
                    self.toast_good("Analyse-cache gewist");
                }
            });
            ui.add_space(4.0);
            ui.label(theme::small_label(format!("PadPlay {} · {} liedjes", env!("CARGO_PKG_VERSION"), self.library.tracks.len())));
        });
    }
}
