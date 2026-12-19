use crate::{
    audio::{AudioDeviceChoice, AudioEngine, TransmissionConfig},
    layout::LayoutEditor,
    model::{
        AppConfig, ButtonGroup, ButtonMode, CONSOLE_GRID, CommunicationChannel, DispatchButton,
        GroupLayout, ZelloConfig,
    },
    ptt::HoldToTalk,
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

#[derive(Default, PartialEq)]
enum SettingsTab {
    #[default]
    General,
    Channels,
    Layout,
}

// Kept outside AppConfig and TransmissionConfig, including their serialized/debug forms.
type SessionPasswords = HashMap<(String, String), String>;

pub struct DispatchApp {
    config: AppConfig,
    draft: AppConfig,
    passwords: SessionPasswords,
    draft_passwords: SessionPasswords,
    screen: Screen,
    settings_tab: SettingsTab,
    layout_editor: LayoutEditor,
    selected: Vec<Uuid>,
    selected_channels: Vec<Uuid>,
    ptt_hold: HoldToTalk,
    editing: Option<Uuid>,
    audio: AudioEngine,
    output_devices: Vec<AudioDeviceChoice>,
    input_devices: Vec<AudioDeviceChoice>,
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
        let mut audio = AudioEngine::new();
        let passwords = SessionPasswords::new();
        audio.configure_zello(&config, &passwords);
        Self {
            selected_channels: config
                .channels
                .first()
                .map(|channel| channel.id)
                .into_iter()
                .collect(),
            ptt_hold: HoldToTalk::default(),
            draft: config.clone(),
            config,
            passwords,
            draft_passwords: SessionPasswords::new(),
            screen: Screen::Dispatch,
            settings_tab: SettingsTab::General,
            layout_editor: LayoutEditor::default(),
            selected: vec![],
            editing: None,
            audio,
            output_devices: AudioEngine::output_devices(),
            input_devices: AudioEngine::input_devices(),
            serial_ports: AudioEngine::serial_ports(),
            last_completed: 0,
            textures: HashMap::new(),
            message,
            manual_ptt: false,
        }
    }

    fn open_settings(&mut self, tab: SettingsTab) {
        self.ptt_hold.cancel();
        self.draft = self.config.clone();
        self.draft_passwords = self.passwords.clone();
        self.settings_tab = tab;
        self.screen = Screen::Settings;
        self.message = None;
    }

    fn apply_saved_settings(&mut self) {
        self.config = self.draft.clone();
        self.passwords = std::mem::take(&mut self.draft_passwords);
        self.passwords.retain(|account, password| {
            !password.is_empty()
                && self.config.channels.iter().any(|channel| {
                    channel
                        .zello
                        .as_ref()
                        .is_some_and(|zello| zello.account() == *account)
                })
        });
        self.audio.configure_zello(&self.config, &self.passwords);
        self.selected_channels
            .retain(|id| self.config.channels.iter().any(|channel| channel.id == *id));
        self.selected
            .retain(|id| self.config.buttons.iter().any(|button| button.id == *id));
        self.message = Some(("Configuración guardada".into(), false));
        self.screen = Screen::Dispatch;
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
        let settings = self.transmission_settings();
        match self.audio.start_transmission(&sequence, settings) {
            Ok(()) => {
                self.message = Some((
                    format!("Despacho iniciado · {} llamado(s)", sequence.len()),
                    false,
                ))
            }
            Err(e) => self.message = Some((format!("{e:#}"), true)),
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
        let settings = self.transmission_settings();
        match self
            .audio
            .play_buttons(&sequence, settings, !self.config.demo_mode)
        {
            Ok(()) => {
                self.message = Some((
                    if self.config.demo_mode {
                        format!("Reproduciendo {} botón(es), sin PTT (demo)", sequence.len())
                    } else {
                        format!("Reproduciendo {} botón(es)", sequence.len())
                    },
                    false,
                ))
            }
            Err(e) => self.message = Some((format!("{e:#}"), true)),
        }
    }

    fn start_manual_ptt(&mut self) {
        let settings = self.transmission_settings();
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
                self.ptt_hold.cancel();
                self.message = Some((format!("{e:#}"), true));
            }
        }
    }

    fn transmission_settings(&self) -> TransmissionConfig {
        TransmissionConfig {
            channels: self
                .config
                .channels
                .iter()
                .filter(|channel| self.selected_channels.contains(&channel.id))
                .cloned()
                .collect(),
            monitor_device: self.config.monitor_device.clone(),
            demo_mode: self.config.demo_mode,
            prekey_ms: self.config.ptt_prekey_ms,
            tone_volume: self.config.master_volume,
            microphone_volume: self.config.microphone_volume,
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
                            .add_enabled(
                                !self.audio.is_transmitting(),
                                egui::Button::new(RichText::new("⚙  Configuración").size(15.0)),
                            )
                            .clicked()
                        {
                            self.open_settings(SettingsTab::General);
                        }
                        if ui
                            .add_enabled(
                                !self.audio.is_transmitting(),
                                egui::Button::new("Diseño consola")
                                    .min_size(Vec2::new(120.0, 32.0)),
                            )
                            .clicked()
                        {
                            self.open_settings(SettingsTab::Layout);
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
            .frame(egui::Frame::new().fill(Color32::from_rgb(24, 32, 45)).inner_margin(14))
            .show(ctx, |ui| {
                // Fixed first row: changing selection, status, or label must never move PTT.
                ui.horizontal(|ui| {
                    let available = (!self.audio.is_transmitting() || self.manual_ptt)
                        && !self.selected_channels.is_empty();
                    let ptt = ui.push_id("manual_ptt", |ui| {
                        ui.add_enabled_ui(available, |ui| {
                            ui.add_sized([280.0, 60.0], egui::Button::new(
                                RichText::new(if !self.manual_ptt { "🎙  MANTENER PARA HABLAR" }
                                    else if self.audio.phase_label() == "INICIANDO ZELLO" { "🎙  INICIANDO ZELLO…" }
                                    else { "🎙  HABLANDO…" })
                                    .strong().size(16.0))
                                .fill(Color32::from_rgb(if self.manual_ptt {235} else {173}, 36, 43)))
                        }).inner
                    }).inner;
                    let held = self.ptt_hold.update(ctx, ptt.rect, available);
                    if held && !self.manual_ptt { self.start_manual_ptt(); }
                    if !held && self.manual_ptt {
                        self.audio.stop();
                        self.manual_ptt = false;
                        self.message = Some(("PTT manual liberado".into(), false));
                    }
                    if ui.add_enabled(self.audio.is_transmitting(), egui::Button::new(
                        RichText::new("■  CORTAR TRANSMISIÓN").strong().size(16.0))
                        .fill(Color32::from_rgb(120, 30, 35)).min_size(Vec2::new(245.0,60.0))).clicked() {
                        self.audio.stop();
                        self.manual_ptt = false;
                        self.ptt_hold.cancel();
                        self.message = Some(("Transmisión detenida".into(), false));
                    }
                    ui.label(format!("{} botón(es)\n{} canal(es)", self.selected.len(), self.selected_channels.len()));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = !self.selected.is_empty() && !self.selected_channels.is_empty() && !self.audio.is_transmitting();
                    if ui.add_enabled(ready, egui::Button::new(RichText::new("▶  REPRODUCIR Y ABRIR PTT").strong())
                        .fill(Color32::from_rgb(196,39,48)).min_size(Vec2::new(280.0,48.0))).clicked() {
                        self.ptt_hold.cancel(); self.play();
                    }
                    if ui.add_enabled(ready, egui::Button::new(RichText::new("▶  SOLO BOTONES").strong())
                        .fill(Color32::from_rgb(45,103,145)).min_size(Vec2::new(175.0,48.0)))
                        .on_hover_text("Reproduce en los canales seleccionados sin micrófono; activa PTT salvo en demo").clicked() {
                        self.ptt_hold.cancel(); self.play_buttons_only();
                    }
                    if ui.add_enabled(!self.audio.is_transmitting(), egui::Button::new("Limpiar selección")
                        .min_size(Vec2::new(150.0,48.0))).clicked() { self.selected.clear(); }
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            self.channel_buttons(ui);
            ui.separator();
            ui.heading("Despachos disponibles");
            ui.label("Selecciona en orden, reproduce los tonos y habla cuando aparezca MICRÓFONO ABIERTO.");
            let groups = if let Err(error) = self.config.validate_layout() {
                ui.colored_label(Color32::YELLOW,format!("Diseño no válido: {error}. Se muestra la distribución inicial."));
                GroupLayout::default_groups(self.config.button_width,self.config.button_height)
            } else { self.config.console_groups() };
            // Keep a full touch card usable even for short groups. Only custom
            // small layouts need workspace scrolling; PTT remains outside it.
            let required_height = groups.iter().map(|layout| 210.0 * CONSOLE_GRID as f32 / layout.rows as f32).fold(0.0_f32,f32::max);
            let canvas_height = ui.available_height().max(required_height);
            egui::ScrollArea::vertical().id_salt("console_workspace").auto_shrink([false,false]).show(ui,|ui| {
            let (canvas, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(1.0),canvas_height),egui::Sense::hover());
            for layout in groups {
                let rect = console_group_rect(canvas,&layout);
                let parent_clip = ui.clip_rect();
                let mut group_ui = ui.new_child(egui::UiBuilder::new()
                    .id_salt(("console_group",format!("{:?}",layout.group)))
                    .max_rect(rect.shrink(8.0))
                    .layout(egui::Layout::top_down(egui::Align::Min)));
                group_ui.set_clip_rect(rect.intersect(parent_clip));
                if self.audio.is_transmitting() { group_ui.disable(); }
                group_ui.painter().rect(rect,8,Color32::from_rgb(27,35,48),Stroke::new(1.0,Color32::from_rgb(62,73,89)),egui::StrokeKind::Inside);
                self.dispatch_group(&mut group_ui,ctx,&layout);
            }
            });
        });
    }

    fn channel_buttons(&mut self, ui: &mut egui::Ui) {
        let idle = !self.audio.is_transmitting();
        let missing_password = !self.config.demo_mode
            && self
                .config
                .channels
                .iter()
                .filter_map(|c| c.zello.as_ref())
                .any(|z| !self.passwords.contains_key(&z.account()));
        ui.horizontal(|ui| {
            ui.heading("Canales de comunicación");
            if missing_password
                && ui
                    .add_enabled(idle, egui::Button::new("Ingresar contraseña de Zello"))
                    .clicked()
            {
                self.open_settings(SettingsTab::Channels);
            }
            self.inline_message(ui);
        });
        ui.label("Selecciona uno o varios canales para tonos y voz.");
        ui.add_enabled_ui(idle, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("channel_scroll")
                .max_height(106.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for channel in &self.config.channels {
                            let selected = self.selected_channels.contains(&channel.id);
                            let mut label = format!(
                                "{} {}",
                                if selected { "[X]" } else { "[ ]" },
                                channel.name
                            );
                            let mut width = 150.0;
                            let mut color = Color32::WHITE;
                            if channel.zello.is_some() {
                                let (status, error) = self.audio.zello_status(channel.id);
                                label.push_str(&format!("\nZello · {status}"));
                                width = 182.0;
                                color = if error {
                                    Color32::from_rgb(255, 188, 108)
                                } else {
                                    Color32::LIGHT_BLUE
                                };
                            }
                            let response = ui.add_sized(
                                [width, 46.0],
                                egui::Button::new(RichText::new(label).strong().color(color))
                                    .selected(selected),
                            );
                            if response.clicked() {
                                if selected {
                                    self.selected_channels.retain(|id| *id != channel.id);
                                } else {
                                    self.selected_channels.push(channel.id);
                                }
                            }
                            if let Some(zello) = &channel.zello {
                                let mut info =
                                    format!("Zello Work · {} / {}", zello.network, zello.channel);
                                if let Some(detail) = self.audio.zello_detail(channel.id) {
                                    info.push_str(&format!("\n{detail}"));
                                }
                                response.on_hover_text(info);
                            }
                        }
                    });
                });
        });
        if let Some(warning) = self.audio.zello_warning() {
            let text = RichText::new(&warning)
                .strong()
                .color(Color32::from_rgb(255, 170, 90));
            ui.add(egui::Label::new(text).truncate())
                .on_hover_text(warning);
        }
        if self.selected_channels.is_empty() {
            ui.colored_label(
                Color32::YELLOW,
                "Selecciona al menos un canal para transmitir.",
            );
        }
        if self.config.demo_mode {
            ui.colored_label(
                Color32::LIGHT_BLUE,
                "DEMO · sin acceso a puertos COM ni a Zello Work",
            );
        }
    }

    fn inline_message(&self, ui: &mut egui::Ui) {
        if let Some((message, error)) = &self.message {
            let color = if *error {
                Color32::from_rgb(255, 135, 135)
            } else {
                Color32::from_rgb(125, 213, 157)
            };
            ui.add(egui::Label::new(RichText::new(message).color(color)).truncate())
                .on_hover_text(message);
        }
    }

    fn dispatch_group(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, layout: &GroupLayout) {
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(layout.title().to_uppercase())
                    .strong()
                    .size(16.0)
                    .color(Color32::from_rgb(218, 222, 229)),
            );
        });
        ui.add_space(8.0);
        let buttons: Vec<_> = self
            .config
            .buttons
            .iter()
            .filter(|button| button.group == layout.group)
            .cloned()
            .collect();
        egui::ScrollArea::vertical()
            .id_salt(("group_scroll", format!("{:?}", layout.group)))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = layout
                    .card_width
                    .clamp(140.0, 240.0)
                    .min(ui.available_width().max(1.0));
                let columns =
                    (((ui.available_width() + 10.0) / (width + 10.0)).floor() as usize).max(1);
                egui::Grid::new(format!("group_{:?}", layout.group))
                    .num_columns(columns)
                    .spacing([10.0, 10.0])
                    .show(ui, |ui| {
                        for (index, button) in buttons.iter().enumerate() {
                            self.dispatch_card(ui, ctx, button, width, layout.card_height);
                            if (index + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
                if buttons.is_empty() {
                    ui.label("Sin botones");
                }
            });
    }

    fn dispatch_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        button: &DispatchButton,
        width: f32,
        height: f32,
    ) {
        let order = self.selected.iter().position(|id| *id == button.id);
        let selected = order.is_some();
        let size = Vec2::new(width, height.clamp(150.0, 260.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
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
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect(rect, 12, fill, stroke, egui::StrokeKind::Inside);
        let center = rect.center().x;
        let image_rect =
            egui::Rect::from_center_size(egui::pos2(center, rect.top() + 36.0), Vec2::splat(48.0));
        if let Some(texture) = button
            .image_path
            .as_deref()
            .and_then(|path| load_texture(ctx, &mut self.textures, path))
        {
            painter.image(
                texture.id,
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.text(
                image_rect.center(),
                egui::Align2::CENTER_CENTER,
                "◆",
                egui::FontId::proportional(30.0),
                Color32::from_rgb(button.color[0], button.color[1], button.color[2]),
            );
        }
        let name_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 10.0, rect.top() + 65.0),
            egui::pos2(rect.right() - 10.0, rect.bottom() - 43.0),
        );
        let galley = painter.layout(
            button.name.clone(),
            egui::FontId::proportional(13.0),
            Color32::WHITE,
            name_rect.width(),
        );
        painter
            .with_clip_rect(name_rect.intersect(ui.clip_rect()))
            .galley(
                egui::pos2(center - galley.size().x / 2.0, name_rect.top()),
                galley,
                Color32::WHITE,
            );
        painter.text(
            egui::pos2(center, rect.bottom() - 31.0),
            egui::Align2::CENTER_CENTER,
            &button.subtitle,
            egui::FontId::proportional(11.0),
            Color32::LIGHT_GRAY,
        );
        if let Some(order) = order {
            painter.text(
                egui::pos2(center, rect.bottom() - 13.0),
                egui::Align2::CENTER_CENTER,
                format!("ORDEN {}", order + 1),
                egui::FontId::proportional(11.0),
                Color32::from_rgb(255, 117, 124),
            );
        }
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
                        self.draft_passwords.clear();
                        self.message = None;
                        self.screen = Screen::Dispatch;
                    }
                    ui.heading(RichText::new("Configuración").color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(RichText::new("Guardar cambios").strong())
                            .clicked()
                        {
                            match storage::save(&self.draft) {
                                Ok(()) => self.apply_saved_settings(),
                                Err(e) => self.message = Some((format!("{e:#}"), true)),
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::General,
                        "General y botones",
                    );
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Channels, "Canales");
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::Layout,
                        "Diseño de la consola",
                    );
                });
                if let Some((message, true)) = &self.message {
                    ui.colored_label(Color32::from_rgb(255, 135, 135), message);
                }
            });
        if self.screen != Screen::Settings {
            return;
        }
        if self.settings_tab == SettingsTab::Channels {
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("channel_editor")
                    .show(ui, |ui| {
                        self.channels_editor(ui);
                    });
            });
            return;
        }
        if self.settings_tab == SettingsTab::Layout {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.layout_editor.show(ui, &mut self.draft);
            });
            return;
        }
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
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut move_button = None;
                    for (index, button) in self.draft.buttons.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let previous = self.draft.buttons[..index]
                                .iter()
                                .rposition(|b| b.group == button.group);
                            let next = self
                                .draft
                                .buttons
                                .iter()
                                .enumerate()
                                .skip(index + 1)
                                .find(|(_, b)| b.group == button.group)
                                .map(|(i, _)| i);
                            if ui
                                .add_enabled(
                                    previous.is_some(),
                                    egui::Button::new("Subir").min_size(Vec2::new(48.0, 36.0)),
                                )
                                .on_hover_text("Subir dentro del grupo")
                                .clicked()
                            {
                                move_button = previous.map(|i| (index, i));
                            }
                            if ui
                                .add_enabled(
                                    next.is_some(),
                                    egui::Button::new("Bajar").min_size(Vec2::new(48.0, 36.0)),
                                )
                                .on_hover_text("Bajar dentro del grupo")
                                .clicked()
                            {
                                move_button = next.map(|i| (index, i));
                            }
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        self.editing == Some(button.id),
                                        &button.name,
                                    )
                                    .wrap(),
                                )
                                .clicked()
                            {
                                self.editing = Some(button.id);
                            }
                        });
                    }
                    if let Some((from, to)) = move_button {
                        self.draft.buttons.swap(from, to);
                    }
                });
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(12.0); ui.heading("General");
                ui.horizontal(|ui| { ui.label("Nombre del cuartel:"); ui.text_edit_singleline(&mut self.draft.station_name); });
                if ui.button("Configurar canales de radio y Zello Work").clicked() {
                    self.settings_tab = SettingsTab::Channels;
                }
                device_selector(ui,"monitor_output","Monitor del operador:",&mut self.draft.monitor_device,&self.output_devices,"Desactivado");
                ui.label("El monitor reproduce el primer canal seleccionado de la lista.");
                self.device_controls(ui);
                ui.horizontal(|ui| { ui.label("Pre-key PTT:"); ui.add(egui::DragValue::new(&mut self.draft.ptt_prekey_ms).range(100..=2000).suffix(" ms")); });
                ui.horizontal(|ui| { ui.label("Volumen de tonos:"); ui.add(egui::Slider::new(&mut self.draft.master_volume, 0.0..=1.0)); });
                ui.horizontal(|ui| { ui.label("Ganancia de micrófono:"); ui.add(egui::Slider::new(&mut self.draft.microphone_volume, 0.0..=2.0)); });
                ui.label(RichText::new("Los canales seleccionados reciben tonos y archivos WAV en orden y luego la voz del micrófono.").color(Color32::GRAY));
                ui.separator();
                ui.heading("Diseño de la consola");
                ui.label("Reordena tarjetas dentro del grupo con Subir/Bajar en la lista. Para mover o redimensionar grupos y tarjetas, abre el diseñador.");
                if ui.button("Abrir diseñador de consola").clicked() { self.settings_tab=SettingsTab::Layout; }
                ui.separator();
                if let Some(id) = self.editing { self.button_editor(ui, id); } else { ui.label("Selecciona un botón para editarlo."); }
            });
        });
    }

    fn device_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Actualizar dispositivos").clicked() {
                self.output_devices = AudioEngine::output_devices();
                self.input_devices = AudioEngine::input_devices();
                self.serial_ports = AudioEngine::serial_ports();
            }
            ui.checkbox(&mut self.draft.demo_mode, "Modo demo");
            ui.weak("En demo solo se reproduce audio local. COM y Zello quedan desactivados.");
        });
    }

    fn add_channel(&mut self, zello: bool) -> Uuid {
        let mut number = self.draft.channels.len() + 1;
        let prefix = if zello { "Zello" } else { "Canal" };
        while self
            .draft
            .channels
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&format!("{prefix} {number}")))
        {
            number += 1;
        }
        let channel = CommunicationChannel {
            name: format!("{prefix} {number}"),
            input_device: self
                .draft
                .channels
                .first()
                .and_then(|c| c.input_device.clone()),
            ptt_port: None,
            zello: zello.then(ZelloConfig::default),
            ..Default::default()
        };
        let id = channel.id;
        self.draft.channels.push(channel);
        id
    }

    fn channels_editor(&mut self, ui: &mut egui::Ui) {
        ui.heading("Canales de comunicación");
        ui.label("Puedes combinar radios y Zello Work. Elige el mismo micrófono para enviar la misma voz a todos los destinos.");
        self.device_controls(ui);
        let mut added = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_sized([168.0, 38.0], egui::Button::new("＋ Agregar interfaz"))
                .clicked()
            {
                added = Some(self.add_channel(false));
            }
            if ui
                .add_sized([184.0, 38.0], egui::Button::new("＋ Agregar Zello Work"))
                .clicked()
            {
                added = Some(self.add_channel(true));
            }
        });
        if self.draft.channels.iter().any(|c| c.zello.is_some()) {
            ui.label("Usa un usuario o Gateway de Zello Work asignado al canal con permiso para transmitir. Guarda los cambios para conectar.");
            ui.weak("La contraseña se comparte entre los canales de la misma cuenta y se pide cada vez que abres la consola.");
        }
        let mut remove = None;
        let can_remove = self.draft.channels.len() > 1;
        for (index, channel) in self.draft.channels.iter_mut().enumerate() {
            ui.push_id(channel.id, |ui| {
                let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("Canal {}", index + 1));
                        let mut digital = channel.zello.is_some();
                        ui.selectable_value(&mut digital, false, "Interfaz física");
                        ui.selectable_value(&mut digital, true, "Zello Work");
                        if digital != channel.zello.is_some() {
                            channel.zello = digital.then(ZelloConfig::default);
                            channel.ptt_port = None;
                            channel.output_device = None;
                        }
                        if ui
                            .add_enabled(can_remove, egui::Button::new("Eliminar canal"))
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Nombre en consola");
                        ui.text_edit_singleline(&mut channel.name);
                    });
                    if let Some(zello) = channel.zello.as_mut() {
                        zello_fields(ui, zello, &mut self.draft_passwords);
                        if self
                            .config
                            .channels
                            .iter()
                            .any(|c| c.id == channel.id && c.zello.as_ref() == Some(zello))
                            && let Some(detail) = self.audio.zello_detail(channel.id)
                        {
                            ui.colored_label(Color32::from_rgb(255, 188, 108), detail);
                        }
                    } else {
                        device_selector(
                            ui,
                            "output",
                            "Salida hacia radio:",
                            &mut channel.output_device,
                            &self.output_devices,
                            "Predeterminada del sistema",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Puerto PTT (RTS):");
                            let selected =
                                channel.ptt_port.clone().unwrap_or_else(|| "Sin PTT".into());
                            egui::ComboBox::from_id_salt("port")
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut channel.ptt_port, None, "Sin PTT");
                                    for port in &self.serial_ports {
                                        ui.selectable_value(
                                            &mut channel.ptt_port,
                                            Some(port.clone()),
                                            port,
                                        );
                                    }
                                });
                        });
                    }
                    device_selector(
                        ui,
                        "input",
                        "Entrada de voz:",
                        &mut channel.input_device,
                        &self.input_devices,
                        "Predeterminada del sistema",
                    );
                });
                if added == Some(channel.id) {
                    frame.response.scroll_to_me(Some(egui::Align::Center));
                }
            });
        }
        if let Some(index) = remove {
            self.draft.channels.remove(index);
        }
        if let Err(error) = self.draft.validate_channels() {
            ui.colored_label(Color32::YELLOW, error);
        }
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
        if let Some(error) = self.audio.take_error() {
            self.audio.stop();
            self.message = Some((error, true));
            self.ptt_hold.cancel();
        }
        if self.manual_ptt
            && (self.screen != Screen::Dispatch
                || !ctx.input(|i| i.focused)
                || !self.audio.is_transmitting())
        {
            self.audio.stop();
            self.manual_ptt = false;
            self.ptt_hold.cancel();
        }
        // Poll ownership, not only TX: an audio callback can clear TX between
        // cleanup and this check, while serial ports still need to be released.
        if self.audio.needs_polling() {
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        } else if !self.config.demo_mode && self.config.channels.iter().any(|c| c.zello.is_some()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        match self.screen {
            Screen::Dispatch => self.dispatch_ui(&ctx),
            Screen::Settings => self.settings_ui(&ctx),
        }
    }
}

fn zello_fields(ui: &mut egui::Ui, zello: &mut ZelloConfig, passwords: &mut SessionPasswords) {
    egui::Grid::new(ui.id().with("zello_fields"))
        .num_columns(2)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            for (caption, value, hint) in [
                (
                    "Red de Zello Work",
                    &mut zello.network,
                    "Nombre de red, sin URL",
                ),
                (
                    "Usuario o Gateway",
                    &mut zello.username,
                    "Usuario de la consola",
                ),
                (
                    "Canal de Zello",
                    &mut zello.channel,
                    "Nombre exacto del canal",
                ),
            ] {
                ui.label(caption);
                ui.add(egui::TextEdit::singleline(value).hint_text(hint));
                ui.end_row();
            }
            ui.label("Contraseña de sesión");
            if zello.network.trim().is_empty() || zello.username.trim().is_empty() {
                ui.weak("Completa la red y el usuario");
            } else {
                let account = zello.account();
                let id = ui.id().with(&account);
                let password = passwords.entry(account).or_default();
                let mut edit = egui::TextEdit::singleline(password)
                    .id(id)
                    .password(true)
                    .hint_text("Solo para esta sesión")
                    .show(ui);
                // The text editor otherwise retains an undo history after cancel or logout.
                edit.state.clear_undoer();
                edit.state.store(ui.ctx(), id);
            }
            ui.end_row();
        });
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

fn device_selector(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut Option<String>,
    devices: &[AudioDeviceChoice],
    default_label: &str,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(
                value
                    .as_ref()
                    .map(|key| {
                        devices
                            .iter()
                            .find(|d| d.key == *key)
                            .map(|d| d.label.as_str())
                            .unwrap_or(if key.starts_with("cpal-id:") {
                                "Dispositivo no disponible"
                            } else {
                                key.as_str()
                            })
                    })
                    .unwrap_or(default_label),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(value, None, default_label);
                for device in devices {
                    ui.selectable_value(value, Some(device.key.clone()), &device.label);
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, epaint::Shape};

    // Construct the UI without loading user files or enumerating audio/serial hardware.
    fn app() -> DispatchApp {
        let mut config = AppConfig::default();
        config.demo_mode = true;
        DispatchApp {
            selected_channels: vec![config.channels[0].id],
            draft: config.clone(),
            config,
            passwords: SessionPasswords::new(),
            draft_passwords: SessionPasswords::new(),
            screen: Screen::Dispatch,
            settings_tab: SettingsTab::General,
            layout_editor: LayoutEditor::default(),
            selected: vec![],
            ptt_hold: HoldToTalk::default(),
            editing: None,
            audio: AudioEngine::new(),
            output_devices: vec![],
            input_devices: vec![],
            serial_ports: vec![],
            last_completed: 0,
            textures: HashMap::new(),
            message: None,
            manual_ptt: false,
        }
    }

    fn render(
        app: &mut DispatchApp,
        ctx: &egui::Context,
        size: Vec2,
        events: Vec<Event>,
    ) -> FullOutput {
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ui| match app.screen {
                Screen::Dispatch => app.dispatch_ui(ui.ctx()),
                Screen::Settings => app.settings_ui(ui.ctx()),
            },
        )
    }

    fn shapes(output: &FullOutput) -> Vec<&Shape> {
        fn flatten<'a>(shape: &'a Shape, result: &mut Vec<&'a Shape>) {
            if let Shape::Vec(children) = shape {
                for child in children {
                    flatten(child, result);
                }
            } else {
                result.push(shape);
            }
        }
        let mut result = vec![];
        for shape in &output.shapes {
            flatten(&shape.shape, &mut result);
        }
        result
    }

    fn label_rect(output: &FullOutput, label: &str) -> Rect {
        shapes(output)
            .iter()
            .find_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing label: {label}"))
    }

    fn button_rect(output: &FullOutput, label: &str) -> Rect {
        let center = label_rect(output, label).center();
        shapes(output)
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) if rect.rect.contains(center) => Some(rect.rect),
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Button background")
    }

    fn click(app: &mut DispatchApp, ctx: &egui::Context, size: Vec2, pos: Pos2) {
        for pressed in [true, false] {
            render(
                app,
                ctx,
                size,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn card_rects(output: &FullOutput) -> Vec<Rect> {
        shapes(output)
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect)
                    if [Color32::from_rgb(34, 43, 57), Color32::from_rgb(54, 31, 35)]
                        .contains(&rect.fill) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn ptt_and_cut_stay_visible_and_stationary_at_supported_window_sizes() {
        for size in [Vec2::new(900.0, 600.0), Vec2::new(1280.0, 800.0)] {
            let ctx = egui::Context::default();
            configure_style(&ctx);
            let mut app = app();
            for _ in 0..2 {
                render(&mut app, &ctx, size, vec![]);
            }
            let initial = render(&mut app, &ctx, size, vec![]);
            let ptt = button_rect(&initial, "🎙  MANTENER PARA HABLAR");
            let cut = button_rect(&initial, "■  CORTAR TRANSMISIÓN");
            let viewport = Rect::from_min_size(Pos2::ZERO, size);
            assert!(viewport.contains_rect(ptt));
            assert!(viewport.contains_rect(cut));

            // Crowding the selector and changing status/counts cannot move a held PTT.
            for index in 0..15 {
                app.config.channels.push(CommunicationChannel {
                    name: format!("Canal adicional {index}"),
                    ptt_port: None,
                    ..Default::default()
                });
            }
            app.selected = app.config.buttons.iter().map(|button| button.id).collect();
            app.manual_ptt = true;
            let talking = render(&mut app, &ctx, size, vec![]);
            assert_eq!(ptt, button_rect(&talking, "🎙  HABLANDO…"));
            assert_eq!(cut, button_rect(&talking, "■  CORTAR TRANSMISIÓN"));
            let idle = render(&mut app, &ctx, size, vec![]);
            assert_eq!(ptt, button_rect(&idle, "🎙  MANTENER PARA HABLAR"));
        }
    }

    #[test]
    fn selecting_cards_preserves_geometry_and_configured_sizes() {
        for (width, height) in [(140.0, 150.0), (240.0, 260.0)] {
            let ctx = egui::Context::default();
            configure_style(&ctx);
            let mut app = app();
            app.config.button_width = width;
            app.config.button_height = height;
            let size = Vec2::new(1280.0, 800.0);
            for _ in 0..2 {
                render(&mut app, &ctx, size, vec![]);
            }
            let before = card_rects(&render(&mut app, &ctx, size, vec![]));
            assert!(!before.is_empty());
            assert_eq!(before[0].size(), Vec2::new(width, height));
            let first = app.config.buttons[0].id;
            click(&mut app, &ctx, size, before[0].center());
            assert_eq!(app.selected, vec![first]);
            let after = card_rects(&render(&mut app, &ctx, size, vec![]));
            assert_eq!(before, after, "Selecting a card moved/resized the grid");
        }
    }

    #[test]
    fn channel_buttons_toggle_routes_and_empty_selection_cannot_transmit() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let first = app.config.channels[0].id;
        let second = CommunicationChannel {
            name: "Apoyo".into(),
            ptt_port: None,
            ..Default::default()
        };
        let second_id = second.id;
        app.config.channels.push(second);
        app.selected.push(app.config.buttons[0].id);
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..2 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        let pos = label_rect(&output, "[ ] Apoyo").center();
        click(&mut app, &ctx, size, pos);
        assert_eq!(app.selected_channels, vec![first, second_id]);
        assert_eq!(app.transmission_settings().channels.len(), 2);

        let output = render(&mut app, &ctx, size, vec![]);
        let pos = label_rect(&output, "[X] Apoyo").center();
        click(&mut app, &ctx, size, pos);
        let output = render(&mut app, &ctx, size, vec![]);
        let pos = label_rect(&output, "[X] Canal 1").center();
        click(&mut app, &ctx, size, pos);
        assert!(app.transmission_settings().channels.is_empty());
        for label in [
            "🎙  MANTENER PARA HABLAR",
            "▶  REPRODUCIR Y ABRIR PTT",
            "▶  SOLO BOTONES",
        ] {
            let output = render(&mut app, &ctx, size, vec![]);
            click(&mut app, &ctx, size, label_rect(&output, label).center());
        }
        assert!(
            app.message.is_none(),
            "Disabled controls attempted to start audio"
        );
        assert!(!app.audio.is_transmitting());
    }

    fn zello_channel(name: &str) -> CommunicationChannel {
        CommunicationChannel {
            name: name.into(),
            ptt_port: None,
            zello: Some(ZelloConfig {
                network: "cbt".into(),
                username: "Central".into(),
                channel: name.into(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn operators_can_select_radios_alone_with_zello_or_zello_alone() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        app.config.channels.push(CommunicationChannel {
            name: "Apoyo".into(),
            ptt_port: Some("COM5".into()),
            ..Default::default()
        });
        app.config.channels.push(zello_channel("Móviles"));
        app.audio.configure_zello(&app.config, &app.passwords);
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..2 {
            render(&mut app, &ctx, size, vec![]);
        }
        let toggle = |app: &mut DispatchApp, label: &str| {
            let output = render(app, &ctx, size, vec![]);
            click(app, &ctx, size, label_rect(&output, label).center());
        };
        toggle(&mut app, "[ ] Apoyo");
        assert_eq!(app.transmission_settings().channels.len(), 2);
        toggle(&mut app, "[ ] Móviles\nZello · Demo");
        let mixed = app.transmission_settings();
        assert_eq!(mixed.channels.len(), 3);
        assert!(mixed.channels[2].zello.is_some());
        toggle(&mut app, "[X] Canal 1");
        toggle(&mut app, "[X] Apoyo");
        let digital = app.transmission_settings();
        assert_eq!(digital.channels.len(), 1);
        assert!(digital.channels[0].zello.is_some());
        assert!(digital.channels[0].ptt_port.is_none());
        assert!(!app.audio.needs_polling());
    }

    #[test]
    fn zello_settings_share_session_secrets_and_discard_unsaved_edits() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let size = Vec2::new(1000.0, 900.0);
        app.open_settings(SettingsTab::Channels);
        app.draft.channels = vec![zello_channel("General"), zello_channel("Apoyo")];
        let key = app.draft.channels[0].zello.as_ref().unwrap().account();
        app.draft_passwords
            .insert(key.clone(), "clave-solo-de-sesion".into());
        app.apply_saved_settings();
        app.open_settings(SettingsTab::Channels);
        assert_eq!(app.draft_passwords.len(), 1);
        assert!(
            !serde_json::to_string(&app.config)
                .unwrap()
                .contains("clave-solo-de-sesion")
        );
        app.draft_passwords
            .insert(key.clone(), "clave-descarte".into());
        for _ in 0..2 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        label_rect(&output, "Contraseña de sesión");
        assert!(
            !shapes(&output)
                .iter()
                .any(|s| matches!(s, Shape::Text(t) if t.galley.text().contains("clave-descarte")))
        );
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "←  Volver").center(),
        );
        assert!(app.draft_passwords.is_empty());
        assert_eq!(app.passwords[&key], "clave-solo-de-sesion");
        app.open_settings(SettingsTab::Channels);
        app.draft_passwords.clear();
        app.apply_saved_settings();
        assert!(app.passwords.is_empty());
    }

    #[test]
    fn switching_kind_never_inherits_a_radio_port_or_output() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        app.config.channels[0].ptt_port = Some("COM4".into());
        app.config.channels[0].output_device = Some("Radio USB".into());
        app.open_settings(SettingsTab::Channels);
        let size = Vec2::new(900.0, 600.0);
        for target in ["Zello Work", "Interfaz física"] {
            for _ in 0..2 {
                render(&mut app, &ctx, size, vec![]);
            }
            let output = render(&mut app, &ctx, size, vec![]);
            click(&mut app, &ctx, size, label_rect(&output, target).center());
            let draft = &app.draft.channels[0];
            assert_eq!(draft.zello.is_some(), target == "Zello Work");
            assert!(draft.ptt_port.is_none() && draft.output_device.is_none());
        }
        assert_eq!(app.config.channels[0].ptt_port.as_deref(), Some("COM4"));
        assert!(app.config.channels[0].zello.is_none());
    }

    #[test]
    fn leaving_settings_does_not_apply_unsaved_channel_or_layout_edits() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let saved_id = app.config.channels[0].id;
        let first_button = app.config.buttons[0].id;
        app.draft.channels[0].name = "Borrador sin guardar".into();
        app.draft.button_width = 240.0;
        app.draft.button_height = 260.0;
        app.draft.buttons.swap(0, 1);
        app.screen = Screen::Settings;
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..2 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "←  Volver").center(),
        );
        assert!(app.screen == Screen::Dispatch);
        let settings = app.transmission_settings();
        assert_eq!(settings.channels[0].id, saved_id);
        assert_eq!(settings.channels[0].name, "Canal 1");
        assert_eq!(app.config.buttons[0].id, first_button);
        let output = render(&mut app, &ctx, size, vec![]);
        assert_eq!(card_rects(&output)[0].size(), Vec2::new(140.0, 150.0));
    }

    #[test]
    fn failed_save_keeps_the_active_configuration_and_editor_open() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let saved_name = app.config.channels[0].name.clone();
        app.draft.channels[0].name.clear(); // Validation fails before any file write.
        app.draft.button_width = 240.0;
        app.screen = Screen::Settings;
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..2 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "Guardar cambios").center(),
        );
        assert!(app.screen == Screen::Settings);
        assert_eq!(app.config.channels[0].name, saved_name);
        assert_eq!(app.config.button_width, 140.0);
        assert!(app.message.as_ref().is_some_and(|(_, error)| *error));
    }
    fn card_named(output: &FullOutput, name: &str) -> Rect {
        let center = label_rect(output, name).center();
        card_rects(output)
            .into_iter()
            .find(|rect| rect.contains(center))
            .unwrap_or_else(|| panic!("Missing card for {name}"))
    }

    fn group_frames(output: &FullOutput) -> Vec<Rect> {
        shapes(output)
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect)
                    if rect.fill == Color32::from_rgb(27, 35, 48)
                        && rect.stroke.width == 1.0
                        && rect.stroke.color == Color32::from_rgb(62, 73, 89) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn saved_group_positions_and_individual_card_sizes_are_rendered() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        app.config.ensure_console_layout();
        app.config.console_layout[0].column = 6;
        app.config.console_layout[0].card_width = 180.0;
        app.config.console_layout[0].card_height = 210.0;
        app.config.console_layout[1].column = 0;
        app.config.console_layout[1].card_width = 220.0;
        app.config.console_layout[1].card_height = 170.0;
        assert!(app.config.validate_layout().is_ok());
        let channel_id = app.selected_channels[0];
        let button_id = app.config.buttons[0].id;
        let size = Vec2::new(1280.0, 800.0);
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        let company = card_named(&output, "Primera Compañía");
        let other = card_named(&output, "Comandancia");
        assert!(
            company.left() > other.right(),
            "Saved left/right positions were ignored"
        );
        assert_eq!(company.size(), Vec2::new(180.0, 210.0));
        assert_eq!(other.size(), Vec2::new(220.0, 170.0));
        let frames = group_frames(&output);
        assert_eq!(frames.len(), 2);
        assert!(!frames[0].intersects(frames[1]));
        click(&mut app, &ctx, size, company.center());
        assert_eq!(app.selected, vec![button_id]);
        assert_eq!(app.selected_channels, vec![channel_id]);
        let selected = render(&mut app, &ctx, size, vec![]);
        assert_eq!(company, card_named(&selected, "Primera Compañía"));
        assert_eq!(other, card_named(&selected, "Comandancia"));
    }

    fn scroll_workspace(
        app: &mut DispatchApp,
        ctx: &egui::Context,
        size: Vec2,
        output: &FullOutput,
    ) {
        let frame = group_frames(output)[0];
        let ptt = button_rect(output, "🎙  MANTENER PARA HABLAR");
        // Group border sits outside its nested card scroll area, so the wheel
        // reaches the outer console workspace even for full-width groups.
        let pos = egui::pos2(frame.right() - 2.0, ptt.top() - 24.0);
        render(
            app,
            ctx,
            size,
            vec![
                Event::PointerMoved(pos),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: Vec2::new(0.0, -4000.0),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        for _ in 0..30 {
            render(app, ctx, size, vec![]);
        }
    }

    fn visible_label(output: &FullOutput, label: &str) -> Option<Rect> {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    let visible = text
                        .galley
                        .rect
                        .translate(text.pos.to_vec2())
                        .intersect(clipped.clip_rect);
                    visible.is_positive().then_some(visible)
                }
                _ => None,
            })
    }

    #[test]
    fn stacked_and_minimum_groups_clip_cards_above_fixed_transmission_controls() {
        for size in [Vec2::new(900.0, 600.0), Vec2::new(1280.0, 800.0)] {
            for minimum in [false, true] {
                let ctx = egui::Context::default();
                configure_style(&ctx);
                let mut app = app();
                for _ in 0..3 {
                    render(&mut app, &ctx, size, vec![]);
                }
                let before = render(&mut app, &ctx, size, vec![]);
                let ptt = button_rect(&before, "🎙  MANTENER PARA HABLAR");
                let cut = button_rect(&before, "■  CORTAR TRANSMISIÓN");
                app.config.ensure_console_layout();
                for (index, group) in app.config.console_layout.iter_mut().enumerate() {
                    group.column = if minimum { index as u8 * 3 } else { 0 };
                    group.row = if minimum { 9 } else { index as u8 * 6 };
                    group.columns = if minimum { 3 } else { 12 };
                    group.rows = if minimum { 3 } else { 6 };
                    group.card_height = 260.0;
                }
                assert!(app.config.validate_layout().is_ok());
                for _ in 0..3 {
                    render(&mut app, &ctx, size, vec![]);
                }
                let initial = render(&mut app, &ctx, size, vec![]);
                scroll_workspace(&mut app, &ctx, size, &initial);
                let output = render(&mut app, &ctx, size, vec![]);
                assert_eq!(ptt, button_rect(&output, "🎙  MANTENER PARA HABLAR"));
                assert_eq!(cut, button_rect(&output, "■  CORTAR TRANSMISIÓN"));
                let frames = group_frames(&output);
                assert_eq!(frames.len(), 2);
                assert!(!frames[0].intersects(frames[1]));
                let mut visible_frames = 0;
                let mut visible_cards = 0;
                for clipped in &output.shapes {
                    if let Shape::Rect(rect) = &clipped.shape {
                        let visible = rect.rect.intersect(clipped.clip_rect);
                        if !visible.is_positive() {
                            continue;
                        }
                        if frames.contains(&rect.rect) {
                            visible_frames += 1;
                            assert!(
                                visible.bottom() < ptt.top(),
                                "Group border painted over PTT"
                            );
                        }
                        if [Color32::from_rgb(34, 43, 57), Color32::from_rgb(54, 31, 35)]
                            .contains(&rect.fill)
                        {
                            visible_cards += 1;
                            assert!(
                                visible.bottom() < ptt.top(),
                                "Card paint escaped its group into PTT"
                            );
                            assert!(
                                frames.iter().any(|frame| frame.contains_rect(visible)),
                                "Card clip escaped its group"
                            );
                        }
                    }
                }
                assert!(
                    visible_frames > 0,
                    "Workspace scrolling did not reveal groups"
                );
                assert!(
                    visible_cards > 0,
                    "Workspace scrolling did not reveal cards"
                );
            }
        }
    }

    #[test]
    fn scrolling_workspace_reveals_lower_group_without_moving_ptt_or_selection() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        app.config.ensure_console_layout();
        for (index, group) in app.config.console_layout.iter_mut().enumerate() {
            group.column = 0;
            group.row = index as u8 * 6;
            group.columns = 12;
            group.rows = 6;
            group.card_height = 150.0;
        }
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let before = render(&mut app, &ctx, size, vec![]);
        let ptt = button_rect(&before, "🎙  MANTENER PARA HABLAR");
        assert!(
            visible_label(&before, "OTROS TONOS").is_none(),
            "Lower group unexpectedly visible before scrolling"
        );
        let channels = app.selected_channels.clone();
        scroll_workspace(&mut app, &ctx, size, &before);
        let after = render(&mut app, &ctx, size, vec![]);
        assert!(
            visible_label(&after, "OTROS TONOS").is_some(),
            "Outer scroll failed to reveal lower group"
        );
        assert_eq!(ptt, button_rect(&after, "🎙  MANTENER PARA HABLAR"));
        assert_eq!(app.selected_channels, channels);
        assert!(app.selected.is_empty());
        assert!(!app.audio.needs_polling());
    }

    #[test]
    fn invalid_loaded_group_geometry_falls_back_without_hiding_groups_or_ptt() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        app.config.ensure_console_layout();
        app.config.console_layout[0].column = 255;
        app.config.console_layout[1].rows = 0;
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        assert_eq!(group_frames(&output).len(), 2);
        assert!(
            label_rect(&output, "COMPAÑÍAS").left() < label_rect(&output, "OTROS TONOS").left()
        );
        assert!(
            Rect::from_min_size(Pos2::ZERO, size)
                .contains_rect(button_rect(&output, "■  CORTAR TRANSMISIÓN"))
        );
        assert!(shapes(&output).iter().any(|shape| matches!(shape,Shape::Text(text) if text.galley.text().starts_with("Diseño no válido:"))));
    }

    #[test]
    fn opening_console_designer_and_leaving_keeps_active_layout_routes_and_selection() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let active = app.config.console_groups();
        let active_channel = app.config.channels[0].id;
        let selected = app.config.buttons[0].id;
        app.selected.push(selected);
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "Diseño consola").center(),
        );
        assert!(app.screen == Screen::Settings);
        assert!(app.settings_tab == SettingsTab::Layout);
        app.draft.ensure_console_layout();
        app.draft.console_layout[0].column = 6;
        app.draft.console_layout[1].column = 0;
        app.draft.console_layout[0].card_height = 250.0;
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "←  Volver").center(),
        );
        assert!(app.screen == Screen::Dispatch);
        assert_eq!(app.config.console_groups(), active);
        assert_eq!(app.config.channels[0].id, active_channel);
        assert_eq!(app.selected_channels, vec![active_channel]);
        assert_eq!(app.selected, vec![selected]);
        assert!(!app.audio.needs_polling());
    }

    #[test]
    fn designer_rejects_overlapping_save_without_applying_draft_or_touching_audio() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut app = app();
        let active = app.config.console_groups();
        app.draft.ensure_console_layout();
        app.draft.console_layout[1].column = 0;
        app.draft.console_layout[1].card_width = 230.0;
        app.screen = Screen::Settings;
        app.settings_tab = SettingsTab::Layout;
        let size = Vec2::new(900.0, 600.0);
        for _ in 0..3 {
            render(&mut app, &ctx, size, vec![]);
        }
        let output = render(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            label_rect(&output, "Guardar cambios").center(),
        );
        assert!(app.screen == Screen::Settings);
        assert!(app.settings_tab == SettingsTab::Layout);
        assert_eq!(app.config.console_groups(), active);
        assert!(
            app.message
                .as_ref()
                .is_some_and(|(message, error)| *error && message.contains("superponen"))
        );
        assert!(!app.audio.needs_polling());
    }
}

fn console_group_rect(canvas: egui::Rect, layout: &GroupLayout) -> egui::Rect {
    let cell = canvas.size() / CONSOLE_GRID as f32;
    egui::Rect::from_min_size(
        canvas.min + egui::vec2(layout.column as f32 * cell.x, layout.row as f32 * cell.y),
        egui::vec2(layout.columns as f32 * cell.x, layout.rows as f32 * cell.y),
    )
    .shrink(4.0)
}
