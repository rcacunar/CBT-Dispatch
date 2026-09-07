use crate::{
    audio::{AudioEngine, TransmissionConfig},
    model::{AppConfig, ButtonGroup, ButtonMode, DispatchButton},
    storage,
};
use egui::{Color32, RichText, Stroke, Vec2};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(PartialEq)]
enum Screen {
    Dispatch,
    Settings,
}

pub struct DispatchApp {
    config: AppConfig,
    draft: AppConfig,
    screen: Screen,
    selected: Vec<Uuid>,
    editing: Option<Uuid>,
    audio: AudioEngine,
    output_devices: Vec<String>,
    input_devices: Vec<String>,
    serial_ports: Vec<String>,
    last_completed: usize,
    textures: HashMap<String, egui::load::SizedTexture>,
    message: Option<(String, bool)>,
    manual_ptt: bool,
}

impl DispatchApp {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        configure_style(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let (config, message) = match storage::load() {
            Ok(c) => (c, None),
            Err(e) => (
                AppConfig::default(),
                Some((format!("Se usó la configuración inicial: {e}"), true)),
            ),
        };
        Self {
            draft: config.clone(),
            config,
            screen: Screen::Dispatch,
            selected: vec![],
            editing: None,
            audio: AudioEngine::new(),
            output_devices: AudioEngine::output_devices(),
            input_devices: AudioEngine::input_devices(),
            serial_ports: AudioEngine::serial_ports(),
            last_completed: 0,
            textures: HashMap::new(),
            message,
            manual_ptt: false,
        }
    }

    fn play(&mut self) {
        self.manual_ptt = false;
        self.last_completed = 0;
        let by_id: HashMap<Uuid, &DispatchButton> =
            self.config.buttons.iter().map(|b| (b.id, b)).collect();
        let sequence: Vec<DispatchButton> = self
            .selected
            .iter()
            .filter_map(|id| by_id.get(id).map(|b| (*b).clone()))
            .collect();
        let settings = TransmissionConfig {
            output_device: self.config.output_device.as_deref(),
            monitor_device: self.config.monitor_device.as_deref(),
            input_device: self.config.input_device.as_deref(),
            ptt_port: if self.config.demo_mode {
                None
            } else {
                self.config.ptt_port.as_deref()
            },
            prekey_ms: self.config.ptt_prekey_ms,
            tone_volume: self.config.master_volume,
            microphone_volume: self.config.microphone_volume,
        };
        match self.audio.start_transmission(&sequence, settings) {
            Ok(()) => {
                self.message = Some((
                    format!("PTT activo · transmitiendo {} llamado(s)", sequence.len()),
                    false,
                ))
            }
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn play_buttons_only(&mut self) {
        self.manual_ptt = false;
        self.last_completed = 0;
        let by_id: HashMap<Uuid, &DispatchButton> =
            self.config.buttons.iter().map(|b| (b.id, b)).collect();
        let sequence: Vec<DispatchButton> = self
            .selected
            .iter()
            .filter_map(|id| by_id.get(id).map(|b| (*b).clone()))
            .collect();
        let settings = TransmissionConfig {
            output_device: self.config.output_device.as_deref(),
            monitor_device: self.config.monitor_device.as_deref(),
            input_device: self.config.input_device.as_deref(),
            ptt_port: if self.config.demo_mode {
                None
            } else {
                self.config.ptt_port.as_deref()
            },
            prekey_ms: self.config.ptt_prekey_ms,
            tone_volume: self.config.master_volume,
            microphone_volume: self.config.microphone_volume,
        };
        match self
            .audio
            .play_buttons(&sequence, settings, !self.config.demo_mode)
        {
            Ok(()) => {
                self.message = Some((
                    if self.config.demo_mode {
                        format!("Reproduciendo {} botón(es), sin PTT (demo)", sequence.len())
                    } else {
                        format!("PTT activo · reproduciendo {} botón(es)", sequence.len())
                    },
                    false,
                ))
            }
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn start_manual_ptt(&mut self) {
        let settings = TransmissionConfig {
            output_device: self.config.output_device.as_deref(),
            monitor_device: self.config.monitor_device.as_deref(),
            input_device: self.config.input_device.as_deref(),
            ptt_port: if self.config.demo_mode {
                None
            } else {
                self.config.ptt_port.as_deref()
            },
            prekey_ms: self.config.ptt_prekey_ms,
            tone_volume: self.config.master_volume,
            microphone_volume: self.config.microphone_volume,
        };
        match self.audio.start_push_to_talk(settings) {
            Ok(()) => {
                self.manual_ptt = true;
                self.message = Some((
                    "PTT manual activo · mantén presionado para hablar".into(),
                    false,
                ));
            }
            Err(e) => {
                self.manual_ptt = false;
                self.message = Some((e.to_string(), true));
            }
        }
    }

    fn dispatch_ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("dispatch_header")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(17, 24, 35))
                    .inner_margin(18),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("CBT DISPATCH")
                                .strong()
                                .size(22.0)
                                .color(Color32::WHITE),
                        );
                        ui.label(
                            RichText::new(&self.config.station_name)
                                .size(13.0)
                                .color(Color32::from_rgb(164, 174, 190)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(RichText::new("⚙  Configuración").size(15.0))
                            .clicked()
                        {
                            self.draft = self.config.clone();
                            self.screen = Screen::Settings;
                        }
                        let status = if self.audio.is_transmitting() {
                            format!("●  {}", self.audio.phase_label())
                        } else {
                            "●  LISTO".into()
                        };
                        let color = if self.audio.is_transmitting() {
                            Color32::from_rgb(255, 183, 77)
                        } else {
                            Color32::from_rgb(89, 193, 120)
                        };
                        ui.label(RichText::new(status).strong().color(color));
                    });
                });
            });

        egui::TopBottomPanel::bottom("dispatch_controls")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(24, 32, 45))
                    .inner_margin(18),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} seleccionado(s)", self.selected.len()))
                            .color(Color32::LIGHT_GRAY),
                    );
                    if ui
                        .add_enabled(
                            !self.selected.is_empty() && !self.audio.is_transmitting(),
                            egui::Button::new(
                                RichText::new("▶  REPRODUCIR Y ABRIR PTT")
                                    .strong()
                                    .size(17.0),
                            )
                            .fill(Color32::from_rgb(196, 39, 48))
                            .min_size(Vec2::new(280.0, 48.0)),
                        )
                        .clicked()
                    {
                        self.play();
                    }
                    let manual_available = !self.audio.is_transmitting() || self.manual_ptt;
                    let ptt_fill = if self.manual_ptt {
                        Color32::from_rgb(235, 62, 67)
                    } else {
                        Color32::from_rgb(173, 36, 43)
                    };
                    let ptt = ui.add_enabled(
                        manual_available,
                        egui::Button::new(
                            RichText::new(if self.manual_ptt {
                                "🎙  HABLANDO…"
                            } else {
                                "🎙  MANTENER PARA HABLAR"
                            })
                            .strong()
                            .size(16.0),
                        )
                        .fill(ptt_fill)
                        .min_size(Vec2::new(245.0, 58.0)),
                    );
                    let held = ptt.is_pointer_button_down_on();
                    if held && !self.manual_ptt {
                        self.start_manual_ptt();
                    }
                    if !held && self.manual_ptt {
                        self.audio.stop();
                        self.manual_ptt = false;
                        self.message = Some(("PTT manual liberado".into(), false));
                    }
                    if ui
                        .add_enabled(
                            !self.selected.is_empty() && !self.audio.is_transmitting(),
                            egui::Button::new(RichText::new("▶  SOLO BOTONES").strong())
                                .fill(Color32::from_rgb(45, 103, 145))
                                .min_size(Vec2::new(175.0, 48.0)),
                        )
                        .on_hover_text(
                            "Reproduce los botones sin micrófono; activa PTT salvo en modo demo",
                        )
                        .clicked()
                    {
                        self.play_buttons_only();
                    }
                    if ui
                        .add_enabled(
                            self.audio.is_transmitting() && !self.manual_ptt,
                            egui::Button::new(RichText::new("■  CORTAR TRANSMISIÓN").strong())
                                .fill(Color32::from_rgb(120, 30, 35))
                                .min_size(Vec2::new(210.0, 48.0)),
                        )
                        .clicked()
                    {
                        self.audio.stop();
                        self.message = Some(("PTT liberado".into(), false));
                    }
                    if ui.button("Limpiar selección").clicked() {
                        self.selected.clear();
                    }
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(14.0);
            ui.heading("Despachos disponibles");
            ui.label(RichText::new("Selecciona en orden, abre PTT, espera los tonos y habla cuando aparezca MICRÓFONO ABIERTO.").color(Color32::GRAY));
            ui.add_space(12.0);
            ui.columns(2, |columns| {
                self.dispatch_group(&mut columns[0], ctx, "COMPAÑÍAS", ButtonGroup::Company);
                self.dispatch_group(&mut columns[1], ctx, "OTROS TONOS", ButtonGroup::Other);
            });
        });
    }

    fn dispatch_group(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        title: &str,
        group: ButtonGroup,
    ) {
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(16.0)
                    .color(Color32::from_rgb(218, 222, 229)),
            );
            ui.add_space(8.0);
        });
        let buttons: Vec<_> = self
            .config
            .buttons
            .iter()
            .filter(|button| button.group == group)
            .cloned()
            .collect();
        // La tarjeta mide 105 px de contenido + 28 px de margen interno y 10 px
        // de separación. Reservar 150 px evita que el Grid exceda su columna.
        let columns = ((ui.available_width() / 150.0).floor() as usize).max(1);
        egui::Grid::new(format!("group_{group:?}"))
            .num_columns(columns)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                for (index, button) in buttons.iter().enumerate() {
                    self.dispatch_card(ui, ctx, button);
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
        if buttons.is_empty() {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Sin botones").color(Color32::GRAY));
            });
        }
    }

    fn dispatch_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, button: &DispatchButton) {
        let order = self.selected.iter().position(|id| *id == button.id);
        let selected = order.is_some();
        let fill = if selected {
            Color32::from_rgb(54, 31, 35)
        } else {
            Color32::from_rgb(34, 43, 57)
        };
        let stroke = if selected {
            Stroke::new(3.0, Color32::from_rgb(226, 64, 73))
        } else {
            Stroke::new(1.0, Color32::from_rgb(62, 73, 89))
        };
        let response = egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(12)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(105.0, 116.0));
                ui.set_max_width(115.0);
                ui.vertical_centered(|ui| {
                    let image_loaded = button
                        .image_path
                        .as_deref()
                        .and_then(|path| load_texture(ctx, &mut self.textures, path));
                    if let Some(texture) = image_loaded {
                        ui.image((texture.id, Vec2::splat(48.0)));
                    } else {
                        ui.label(RichText::new("◆").size(30.0).color(Color32::from_rgb(
                            button.color[0],
                            button.color[1],
                            button.color[2],
                        )));
                    }
                    ui.label(
                        RichText::new(&button.name)
                            .strong()
                            .size(13.0)
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        RichText::new(&button.subtitle)
                            .size(11.0)
                            .color(Color32::from_rgb(164, 174, 190)),
                    );
                    ui.add_sized(
                        [100.0, 16.0],
                        egui::Label::new(if let Some(order) = order {
                            RichText::new(format!("ORDEN {}", order + 1))
                                .strong()
                                .size(11.0)
                                .color(Color32::from_rgb(255, 117, 124))
                        } else {
                            RichText::new(" ").size(11.0)
                        }),
                    );
                });
            })
            .response
            .interact(egui::Sense::click());
        if response.clicked() {
            if selected {
                self.selected.retain(|id| *id != button.id);
            } else {
                self.selected.push(button.id);
            }
        }
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("settings_header")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(17, 24, 35))
                    .inner_margin(16),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("←  Volver").clicked() {
                        self.screen = Screen::Dispatch;
                    }
                    ui.heading(RichText::new("Configuración").color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(RichText::new("Guardar cambios").strong())
                            .clicked()
                        {
                            self.config = self.draft.clone();
                            match storage::save(&self.config) {
                                Ok(()) => {
                                    self.message = Some(("Configuración guardada".into(), false));
                                    self.screen = Screen::Dispatch;
                                }
                                Err(e) => self.message = Some((e.to_string(), true)),
                            }
                        }
                    });
                });
            });
        egui::SidePanel::left("button_list")
            .exact_width(290.0)
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.heading("Botones");
                if ui.button("＋ Crear botón").clicked() {
                    let b = DispatchButton::default();
                    self.editing = Some(b.id);
                    self.draft.buttons.push(b);
                }
                ui.separator();
                for button in &self.draft.buttons {
                    if ui
                        .selectable_label(self.editing == Some(button.id), &button.name)
                        .clicked()
                    {
                        self.editing = Some(button.id);
                    }
                }
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(12.0); ui.heading("General");
                ui.horizontal(|ui| { ui.label("Nombre del cuartel:"); ui.text_edit_singleline(&mut self.draft.station_name); });
                ui.horizontal(|ui| {
                    ui.label("Salida hacia radio:");
                    let selected = self.draft.output_device.clone().unwrap_or_else(|| "Predeterminada del sistema".into());
                    egui::ComboBox::from_id_salt("radio_output").selected_text(selected).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.output_device, None, "Predeterminada del sistema");
                        for device in &self.output_devices { ui.selectable_value(&mut self.draft.output_device, Some(device.clone()), device); }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Monitor del operador:");
                    let selected = self.draft.monitor_device.clone().unwrap_or_else(|| "Desactivado".into());
                    egui::ComboBox::from_id_salt("monitor_output").selected_text(selected).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.monitor_device, None, "Desactivado");
                        for device in &self.output_devices { ui.selectable_value(&mut self.draft.monitor_device, Some(device.clone()), device); }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Micrófono del operador:");
                    let selected = self.draft.input_device.clone().unwrap_or_else(|| "Predeterminado del sistema".into());
                    egui::ComboBox::from_id_salt("microphone_input").selected_text(selected).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.input_device, None, "Predeterminado del sistema");
                        for device in &self.input_devices { ui.selectable_value(&mut self.draft.input_device, Some(device.clone()), device); }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Puerto PTT (RTS):");
                    let selected = self.draft.ptt_port.clone().unwrap_or_else(|| "Sin PTT".into());
                    ui.add_enabled_ui(!self.draft.demo_mode, |ui| {
                        egui::ComboBox::from_id_salt("ptt_port").selected_text(selected).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.draft.ptt_port, None, "Sin PTT");
                            for port in &self.serial_ports { ui.selectable_value(&mut self.draft.ptt_port, Some(port.clone()), port); }
                        });
                    });
                    if ui.button("Actualizar dispositivos").clicked() {
                        self.output_devices = AudioEngine::output_devices();
                        self.input_devices = AudioEngine::input_devices();
                        self.serial_ports = AudioEngine::serial_ports();
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.draft.demo_mode, "Modo demo (no usar puerto COM)");
                    ui.label(RichText::new("El audio funciona normalmente, pero RTS nunca se activa.").color(Color32::GRAY));
                });
                ui.horizontal(|ui| { ui.label("Pre-key PTT:"); ui.add(egui::DragValue::new(&mut self.draft.ptt_prekey_ms).range(100..=2000).suffix(" ms")); });
                ui.horizontal(|ui| { ui.label("Volumen de tonos:"); ui.add(egui::Slider::new(&mut self.draft.master_volume, 0.0..=1.0)); });
                ui.horizontal(|ui| { ui.label("Ganancia de micrófono:"); ui.add(egui::Slider::new(&mut self.draft.microphone_volume, 0.0..=2.0)); });
                ui.label(RichText::new("La salida hacia radio y el monitor reciben tonos y, después, el audio del micrófono.").color(Color32::GRAY));
                ui.separator();
                if let Some(id) = self.editing { self.button_editor(ui, id); } else { ui.label("Selecciona un botón para editarlo."); }
            });
        });
    }

    fn button_editor(&mut self, ui: &mut egui::Ui, id: Uuid) {
        let Some(index) = self.draft.buttons.iter().position(|b| b.id == id) else {
            self.editing = None;
            return;
        };
        let button = &mut self.draft.buttons[index];
        ui.heading("Botón de despacho");
        egui::Grid::new("editor_grid")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .show(ui, |ui| {
                ui.label("Nombre");
                ui.text_edit_singleline(&mut button.name);
                ui.end_row();
                ui.label("Descripción");
                ui.text_edit_singleline(&mut button.subtitle);
                ui.end_row();
                ui.label("Grupo");
                egui::ComboBox::from_id_salt("button_group")
                    .selected_text(match button.group {
                        ButtonGroup::Company => "Compañías",
                        ButtonGroup::Other => "Otros tonos",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut button.group, ButtonGroup::Company, "Compañías");
                        ui.selectable_value(&mut button.group, ButtonGroup::Other, "Otros tonos");
                    });
                ui.end_row();
                ui.label("Modo");
                egui::ComboBox::from_id_salt("button_mode")
                    .selected_text(match button.mode {
                        ButtonMode::QuickCall2 => "Quick Call II",
                        ButtonMode::Audio => "Reproducir audio",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut button.mode,
                            ButtonMode::QuickCall2,
                            "Quick Call II",
                        );
                        ui.selectable_value(
                            &mut button.mode,
                            ButtonMode::Audio,
                            "Reproducir audio",
                        );
                    });
                ui.end_row();
                ui.label("Imagen");
                ui.horizontal(|ui| {
                    ui.label(button.image_path.as_deref().unwrap_or("Sin imagen"));
                    if ui.button("Elegir…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Imagen", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                        {
                            match storage::import_image(&path) {
                                Ok(imported) => button.image_path = Some(imported),
                                Err(error) => self.message = Some((error.to_string(), true)),
                            }
                        }
                    }
                    if button.image_path.is_some() && ui.button("Quitar").clicked() {
                        button.image_path = None;
                    }
                });
                ui.end_row();
            });
        if button.mode == ButtonMode::Audio {
            ui.add_space(12.0);
            ui.heading("Archivo de audio");
            ui.horizontal(|ui| {
                ui.label(
                    button
                        .audio_path
                        .as_deref()
                        .unwrap_or("Sin audio configurado"),
                );
                if ui.button("Elegir WAV…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Audio WAV", &["wav"])
                        .pick_file()
                {
                    match storage::import_audio(&path) {
                        Ok(imported) => button.audio_path = Some(imported),
                        Err(error) => self.message = Some((error.to_string(), true)),
                    }
                }
                if button.audio_path.is_some() && ui.button("Quitar").clicked() {
                    button.audio_path = None;
                }
            });
            ui.label(RichText::new("Se admite WAV PCM o IEEE float; el archivo se copia a los recursos de la aplicación.").color(Color32::GRAY));
        }
        ui.add_space(12.0);
        ui.add_enabled_ui(button.mode == ButtonMode::QuickCall2, |ui| {
        ui.heading("Tonos Motorola Quick Call II");
        ui.label(RichText::new("Secuencia de dos tonos: A seguido por B. Los tiempos típicos son 1.000 ms por tono.").color(Color32::GRAY));
        egui::Grid::new("tone_grid")
            .num_columns(3)
            .spacing([18.0, 8.0])
            .show(ui, |ui| {
                ui.label("Tono A");
                ui.add(
                    egui::DragValue::new(&mut button.tone_a_hz)
                        .range(300.0..=3000.0)
                        .speed(0.1)
                        .suffix(" Hz"),
                );
                ui.add(
                    egui::DragValue::new(&mut button.tone_a_ms)
                        .range(100..=5000)
                        .suffix(" ms"),
                );
                ui.end_row();
                ui.label("Tono B");
                ui.add(
                    egui::DragValue::new(&mut button.tone_b_hz)
                        .range(300.0..=3000.0)
                        .speed(0.1)
                        .suffix(" Hz"),
                );
                ui.add(
                    egui::DragValue::new(&mut button.tone_b_ms)
                        .range(100..=5000)
                        .suffix(" ms"),
                );
                ui.end_row();
                ui.label("Pausa A/B");
                ui.add(
                    egui::DragValue::new(&mut button.gap_ms)
                        .range(0..=2000)
                        .suffix(" ms"),
                );
                ui.label("");
                ui.end_row();
            });
        });
        ui.add_space(18.0);
        if ui
            .button(RichText::new("Eliminar botón").color(Color32::from_rgb(255, 115, 120)))
            .clicked()
        {
            self.draft.buttons.remove(index);
            self.editing = None;
        }
    }
}

impl eframe::App for DispatchApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let completed = self.audio.completed_buttons();
        if completed > self.last_completed {
            let remove = (completed - self.last_completed).min(self.selected.len());
            self.selected.drain(0..remove);
            self.last_completed = completed;
        }
        self.audio.finish_if_complete();
        if self.audio.is_transmitting() {
            ctx.request_repaint();
        }
        match self.screen {
            Screen::Dispatch => self.dispatch_ui(&ctx),
            Screen::Settings => self.settings_ui(&ctx),
        }
        if let Some((message, error)) = &self.message {
            let color = if *error {
                Color32::from_rgb(220, 70, 75)
            } else {
                Color32::from_rgb(54, 145, 89)
            };
            egui::Area::new("toast".into())
                .anchor(egui::Align2::RIGHT_TOP, [-20.0, 90.0])
                .show(&ctx, |ui| {
                    egui::Frame::new()
                        .fill(color)
                        .corner_radius(8)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            ui.label(RichText::new(message).color(Color32::WHITE));
                        });
                });
        }
    }
}

fn configure_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(27, 35, 48);
    visuals.window_fill = Color32::from_rgb(27, 35, 48);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(44, 54, 69);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(60, 72, 89);
    ctx.set_visuals(visuals);
}

fn load_texture(
    ctx: &egui::Context,
    textures: &mut HashMap<String, egui::load::SizedTexture>,
    path: &str,
) -> Option<egui::load::SizedTexture> {
    if let Some(texture) = textures.get(path) {
        return Some(*texture);
    }
    let resolved = storage::resolve_path(path);
    let bytes = std::fs::read(&resolved).ok()?;
    let image = egui::Image::from_bytes(path.to_owned(), Arc::<[u8]>::from(bytes));
    let poll = image.load_for_size(ctx, Vec2::splat(96.0)).ok()?;
    let egui::load::TexturePoll::Ready { texture } = poll else {
        return None;
    };
    textures.insert(path.to_owned(), texture);
    Some(texture)
}
