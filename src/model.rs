use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonGroup {
    #[default]
    Company,
    Other,
}

pub const CONSOLE_GRID: u8 = 12;

/// Group placement uses a logical grid so saved layouts adapt to the viewport.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupLayout {
    pub group: ButtonGroup,
    pub column: u8,
    pub row: u8,
    pub columns: u8,
    pub rows: u8,
    pub card_width: f32,
    pub card_height: f32,
}

impl GroupLayout {
    pub fn title(&self) -> &'static str {
        match self.group {
            ButtonGroup::Company => "Compañías",
            ButtonGroup::Other => "Otros tonos",
        }
    }

    pub fn default_groups(card_width: f32, card_height: f32) -> Vec<Self> {
        let card_width = if card_width.is_finite() {
            card_width.clamp(140.0, 240.0)
        } else {
            140.0
        };
        let card_height = if card_height.is_finite() {
            card_height.clamp(150.0, 260.0)
        } else {
            150.0
        };
        [ButtonGroup::Company, ButtonGroup::Other]
            .into_iter()
            .enumerate()
            .map(|(index, group)| Self {
                group,
                column: index as u8 * 6,
                row: 0,
                columns: 6,
                rows: CONSOLE_GRID,
                card_width,
                card_height,
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonMode {
    #[default]
    QuickCall2,
    Audio,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DispatchButton {
    pub id: Uuid,
    pub name: String,
    pub subtitle: String,
    pub image_path: Option<String>,
    pub color: [u8; 3],
    pub group: ButtonGroup,
    pub mode: ButtonMode,
    pub audio_path: Option<String>,
    pub tone_a_hz: f32,
    pub tone_b_hz: f32,
    pub tone_a_ms: u32,
    pub tone_b_ms: u32,
    pub gap_ms: u32,
}

impl Default for DispatchButton {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Nueva compañía".into(),
            subtitle: "Quick Call II".into(),
            image_path: None,
            color: [190, 36, 45],
            group: ButtonGroup::Company,
            mode: ButtonMode::QuickCall2,
            audio_path: None,
            tone_a_hz: 600.9,
            tone_b_hz: 746.8,
            tone_a_ms: 1000,
            tone_b_ms: 1000,
            gap_ms: 0,
        }
    }
}

/// Only routing data is persisted. Passwords belong to the running session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ZelloConfig {
    pub network: String,
    pub username: String,
    pub channel: String,
}

impl ZelloConfig {
    pub fn account(&self) -> (String, String) {
        (
            self.network.to_ascii_lowercase(),
            self.username.to_lowercase(),
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        // The network is a single path component of the fixed Zello Work endpoint.
        if self.network.is_empty()
            || !self
                .network
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("Escribe solo el nombre de la red Zello Work, sin URL ni espacios".into());
        }
        for (name, value) in [("usuario", &self.username), ("canal", &self.channel)] {
            if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
                return Err(format!(
                    "El {name} de Zello Work debe tener un nombre válido sin espacios en los extremos"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CommunicationChannel {
    pub id: Uuid,
    pub name: String,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    pub ptt_port: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zello: Option<ZelloConfig>,
}

fn default_ptt_port() -> Option<String> {
    // Do not guess which /dev/tty* device controls a radio.
    cfg!(windows).then(|| "COM4".to_owned())
}

impl Default for CommunicationChannel {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Canal 1".into(),
            output_device: None,
            input_device: None,
            ptt_port: default_ptt_port(),
            zello: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub station_name: String,
    pub buttons: Vec<DispatchButton>,
    // A missing field must deserialize empty so legacy device settings can migrate.
    #[serde(default)]
    pub channels: Vec<CommunicationChannel>,
    pub output_device: Option<String>,
    pub monitor_device: Option<String>,
    pub input_device: Option<String>,
    pub ptt_port: Option<String>,
    pub demo_mode: bool,
    pub ptt_prekey_ms: u32,
    pub master_volume: f32,
    pub microphone_volume: f32,
    pub button_width: f32,
    pub button_height: f32,
    #[serde(default)]
    pub console_layout: Vec<GroupLayout>,
}

impl AppConfig {
    /// An empty layout is the legacy side-by-side view with its original card sizes.
    pub fn console_groups(&self) -> Vec<GroupLayout> {
        if self.console_layout.is_empty() {
            GroupLayout::default_groups(self.button_width, self.button_height)
        } else {
            self.console_layout.clone()
        }
    }

    pub fn ensure_console_layout(&mut self) {
        if self.console_layout.is_empty() {
            self.console_layout =
                GroupLayout::default_groups(self.button_width, self.button_height);
        }
    }

    pub fn validate_layout(&self) -> Result<(), String> {
        // Missing layout in older files retains the original console arrangement.
        if self.console_layout.is_empty() {
            return Ok(());
        }
        if self.console_layout.len() != 2 {
            return Err("El diseño debe incluir Compañías y Otros tonos una sola vez".into());
        }
        let mut company = false;
        let mut other = false;
        for layout in &self.console_layout {
            let seen = match layout.group {
                ButtonGroup::Company => &mut company,
                ButtonGroup::Other => &mut other,
            };
            if *seen {
                return Err(format!(
                    "El grupo '{}' está repetido en el diseño",
                    layout.title()
                ));
            }
            *seen = true;
            if layout.columns < 3
                || layout.rows < 3
                || u16::from(layout.column) + u16::from(layout.columns) > u16::from(CONSOLE_GRID)
                || u16::from(layout.row) + u16::from(layout.rows) > u16::from(CONSOLE_GRID)
            {
                return Err(format!(
                    "El grupo '{}' debe ocupar al menos 3 × 3 celdas y quedar dentro del área de diseño",
                    layout.title()
                ));
            }
            if !layout.card_width.is_finite()
                || !layout.card_height.is_finite()
                || !(140.0..=240.0).contains(&layout.card_width)
                || !(150.0..=260.0).contains(&layout.card_height)
            {
                return Err(format!(
                    "Las tarjetas de '{}' deben medir entre 140 y 240 px de ancho y entre 150 y 260 px de alto",
                    layout.title()
                ));
            }
        }
        let first = &self.console_layout[0];
        let second = &self.console_layout[1];
        let overlap_x = first.column < second.column + second.columns
            && second.column < first.column + first.columns;
        let overlap_y = first.row < second.row + second.rows && second.row < first.row + first.rows;
        if overlap_x && overlap_y {
            return Err("Los grupos se superponen; sepáralos antes de guardar el diseño".into());
        }
        Ok(())
    }

    pub fn ensure_channels(&mut self) {
        if self.channels.is_empty() {
            self.channels.push(CommunicationChannel {
                output_device: self.output_device.clone(),
                input_device: self.input_device.clone(),
                ptt_port: self.ptt_port.clone(),
                ..Default::default()
            });
        }
        // Older JSON without a port inherits the physical channel default.
        // A digital route can never own that line, even if an old field is present.
        for channel in &mut self.channels {
            if channel.zello.is_some() {
                channel.output_device = None;
                channel.ptt_port = None;
            }
        }
    }

    pub fn validate_channels(&self) -> Result<(), String> {
        if self.channels.is_empty() {
            return Err("Configura al menos un canal".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut outputs = HashSet::new();
        let mut ports = HashSet::new();
        let mut zello_destinations = HashSet::new();
        let mut zello_counts = HashMap::new();
        for channel in &self.channels {
            if channel.name.trim().is_empty() {
                return Err("Todos los canales deben tener nombre".into());
            }
            if !ids.insert(channel.id) {
                return Err("Hay canales con el mismo identificador".into());
            }
            if !names.insert(channel.name.trim().to_lowercase()) {
                return Err(format!(
                    "El nombre de canal '{}' está repetido",
                    channel.name
                ));
            }
            if let Some(zello) = &channel.zello {
                zello
                    .validate()
                    .map_err(|error| format!("{} · {error}", channel.name))?;
                if !zello_destinations.insert((
                    zello.network.to_ascii_lowercase(),
                    zello.channel.to_lowercase(),
                )) {
                    return Err(format!(
                        "El canal Zello Work '{}' está repetido en la red '{}'",
                        zello.channel, zello.network
                    ));
                }
                let count = zello_counts.entry(zello.account()).or_insert(0);
                *count += 1;
                if *count > 100 {
                    return Err(format!(
                        "La cuenta '{}' admite hasta 100 canales de Zello Work por sesión",
                        zello.username
                    ));
                }
            }
            for (label, value) in [
                ("entrada", &channel.input_device),
                ("salida", &channel.output_device),
                ("puerto PTT", &channel.ptt_port),
            ] {
                if value.as_ref().is_some_and(|value| value.trim().is_empty()) {
                    return Err(format!("El {label} de '{}' está vacío", channel.name));
                }
            }
            if channel.zello.is_some() {
                continue;
            }
            if let Some(output) = &channel.output_device
                && !outputs.insert(output.clone())
            {
                return Err(format!(
                    "La salida de '{}' está asignada a más de un canal",
                    channel.name
                ));
            }
            if let Some(port) = &channel.ptt_port
                && !ports.insert(port.trim().to_lowercase())
            {
                return Err(format!(
                    "El puerto PTT '{port}' está asignado a más de un canal"
                ));
            }
        }
        Ok(())
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let mk =
            |name: &str, subtitle: &str, a: f32, b: f32, color: [u8; 3], group: ButtonGroup| {
                DispatchButton {
                    name: name.into(),
                    subtitle: subtitle.into(),
                    tone_a_hz: a,
                    tone_b_hz: b,
                    color,
                    group,
                    ..Default::default()
                }
            };
        Self {
            station_name: "Central de Alarmas".into(),
            buttons: vec![
                mk(
                    "Primera Compañía",
                    "Bomba",
                    610.9,
                    746.8,
                    [190, 36, 45],
                    ButtonGroup::Company,
                ),
                mk(
                    "Segunda Compañía",
                    "Rescate",
                    669.9,
                    832.5,
                    [29, 91, 150],
                    ButtonGroup::Company,
                ),
                mk(
                    "Tercera Compañía",
                    "Escala",
                    788.5,
                    979.9,
                    [198, 132, 25],
                    ButtonGroup::Company,
                ),
                mk(
                    "Cuarta Compañía",
                    "Bomba",
                    832.5,
                    1036.6,
                    [144, 56, 131],
                    ButtonGroup::Company,
                ),
                mk(
                    "Quinta Compañía",
                    "Bomba",
                    879.0,
                    1092.4,
                    [185, 72, 35],
                    ButtonGroup::Company,
                ),
                mk(
                    "Sexta Compañía",
                    "Bomba",
                    928.1,
                    1153.4,
                    [34, 126, 107],
                    ButtonGroup::Company,
                ),
                mk(
                    "Séptima Compañía",
                    "Bomba",
                    979.9,
                    1217.8,
                    [121, 91, 36],
                    ButtonGroup::Company,
                ),
                mk(
                    "Octava Compañía",
                    "Bomba",
                    1034.7,
                    1285.8,
                    [49, 102, 166],
                    ButtonGroup::Company,
                ),
                mk(
                    "Novena Compañía",
                    "Bomba",
                    1092.4,
                    1357.6,
                    [166, 52, 71],
                    ButtonGroup::Company,
                ),
                mk(
                    "Décima Compañía",
                    "Bomba",
                    1153.4,
                    1433.4,
                    [93, 113, 49],
                    ButtonGroup::Company,
                ),
                mk(
                    "Undécima Compañía",
                    "Bomba",
                    1217.8,
                    1513.5,
                    [112, 65, 151],
                    ButtonGroup::Company,
                ),
                mk(
                    "Duodécima Compañía",
                    "Bomba",
                    600.9,
                    746.8,
                    [45, 123, 152],
                    ButtonGroup::Company,
                ),
                mk(
                    "Decimotercera Compañía",
                    "Bomba",
                    1357.6,
                    1687.2,
                    [180, 91, 36],
                    ButtonGroup::Company,
                ),
                mk(
                    "Decimocuarta Compañía",
                    "Bomba",
                    1433.4,
                    1778.6,
                    [52, 132, 68],
                    ButtonGroup::Company,
                ),
                mk(
                    "Decimoquinta Compañía",
                    "Bomba",
                    1513.5,
                    1875.0,
                    [103, 112, 137],
                    ButtonGroup::Company,
                ),
                mk(
                    "Comandancia",
                    "Oficialidad",
                    569.1,
                    707.3,
                    [52, 118, 81],
                    ButtonGroup::Other,
                ),
            ],
            channels: vec![CommunicationChannel::default()],
            output_device: None,
            monitor_device: None,
            input_device: None,
            ptt_port: default_ptt_port(),
            demo_mode: false,
            ptt_prekey_ms: 300,
            master_volume: 0.7,
            microphone_volume: 1.0,
            button_width: 140.0,
            button_height: 150.0,
            console_layout: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_layout_keeps_original_card_sizes_until_materialized() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{"button_width":193.0,"button_height":210.0,"ptt_port":"COM8"}"#,
        )
        .unwrap();
        assert!(config.console_layout.is_empty());
        let groups = config.console_groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].card_width, 193.0);
        assert_eq!(groups[1].card_height, 210.0);
        assert_eq!((groups[0].column, groups[1].column), (0, 6));
        config.ensure_console_layout();
        assert_eq!(config.console_layout, groups);
        assert!(config.validate_layout().is_ok());
        config.console_layout[0].card_width = 220.0;
        config.ensure_console_layout();
        assert_eq!(config.console_layout[0].card_width, 220.0);
    }

    #[test]
    fn console_layout_roundtrips_and_keeps_radio_and_button_parameters() {
        let mut config = AppConfig::default();
        config.channels[0].ptt_port = Some("COM9".into());
        config.ptt_prekey_ms = 520;
        config.master_volume = 0.35;
        let before_channels = serde_json::to_value(&config.channels).unwrap();
        let before_buttons = serde_json::to_value(&config.buttons).unwrap();
        config.ensure_console_layout();
        config.console_layout[0].columns = 12;
        config.console_layout[0].rows = 8;
        config.console_layout[0].card_width = 190.0;
        config.console_layout[1].column = 0;
        config.console_layout[1].row = 8;
        config.console_layout[1].columns = 12;
        config.console_layout[1].rows = 4;
        assert!(config.validate_layout().is_ok());
        let loaded: AppConfig =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(loaded.console_layout, config.console_layout);
        assert_eq!(
            serde_json::to_value(&loaded.channels).unwrap(),
            before_channels
        );
        assert_eq!(
            serde_json::to_value(&loaded.buttons).unwrap(),
            before_buttons
        );
        assert_eq!(loaded.ptt_prekey_ms, 520);
        assert_eq!(loaded.master_volume, 0.35);
    }

    #[test]
    fn layout_rejects_overlaps_duplicate_or_missing_groups() {
        let mut config = AppConfig::default();
        config.ensure_console_layout();
        config.console_layout[1].column = 5;
        assert!(config.validate_layout().unwrap_err().contains("superponen"));
        config.console_layout[1].column = 6;
        config.console_layout[1].group = ButtonGroup::Company;
        assert!(config.validate_layout().unwrap_err().contains("repetido"));
        config.console_layout.pop();
        assert!(config.validate_layout().is_err());
    }

    #[test]
    fn layout_rejects_out_of_bounds_small_and_nonfinite_geometry() {
        let defaults = GroupLayout::default_groups(140.0, 150.0);
        let mut config = AppConfig::default();
        for invalid in [
            GroupLayout {
                column: 255,
                ..defaults[0].clone()
            },
            GroupLayout {
                rows: 255,
                ..defaults[0].clone()
            },
            GroupLayout {
                columns: 2,
                ..defaults[0].clone()
            },
            GroupLayout {
                card_width: f32::NAN,
                ..defaults[0].clone()
            },
            GroupLayout {
                card_height: f32::INFINITY,
                ..defaults[0].clone()
            },
            GroupLayout {
                card_height: 149.0,
                ..defaults[0].clone()
            },
        ] {
            config.console_layout = vec![invalid, defaults[1].clone()];
            assert!(config.validate_layout().is_err());
        }
    }

    #[test]
    fn groups_may_touch_edges_in_both_orientations() {
        let mut config = AppConfig::default();
        config.ensure_console_layout();
        assert!(config.validate_layout().is_ok());
        config.console_layout[0].columns = 12;
        config.console_layout[0].rows = 6;
        config.console_layout[1].column = 0;
        config.console_layout[1].row = 6;
        config.console_layout[1].columns = 12;
        config.console_layout[1].rows = 6;
        assert!(config.validate_layout().is_ok());
    }

    #[test]
    fn legacy_devices_migrate_without_replacing_operational_settings() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{"output_device":"Radio USB","input_device":"Mic USB","ptt_port":"COM8","master_volume":0.35,"ptt_prekey_ms":520}"#,
        ).unwrap();
        assert!(config.channels.is_empty());
        config.ensure_channels();
        assert_eq!(config.channels.len(), 1);
        assert_eq!(
            config.channels[0].output_device.as_deref(),
            Some("Radio USB")
        );
        assert_eq!(config.channels[0].input_device.as_deref(), Some("Mic USB"));
        assert_eq!(config.channels[0].ptt_port.as_deref(), Some("COM8"));
        assert_eq!(config.master_volume, 0.35);
        assert_eq!(config.ptt_prekey_ms, 520);
        assert_eq!(config.button_width, 140.0);
        assert_eq!(config.button_height, 150.0);
        let channel_id = config.channels[0].id;
        config.ensure_channels();
        assert_eq!(config.channels[0].id, channel_id);
    }

    #[test]
    fn legacy_absent_port_remains_disabled() {
        let mut config: AppConfig = serde_json::from_str(r#"{"ptt_port":null}"#).unwrap();
        config.ensure_channels();
        assert!(config.channels[0].ptt_port.is_none());
        assert!(config.channels[0].zello.is_none());
    }

    #[test]
    fn zello_channels_ignore_legacy_radio_defaults_and_preserve_the_microphone() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{
            "ptt_port":"COM8",
            "channels":[{"name":"Móviles","input_device":"Mic USB",
                "zello":{"network":"cbt","username":"central","channel":"Despacho general"}}]
        }"#,
        )
        .unwrap();
        config.ensure_channels();
        assert!(config.validate_channels().is_ok());
        let saved = serde_json::to_string(&config).unwrap();
        let loaded: AppConfig = serde_json::from_str(&saved).unwrap();
        let channel = &loaded.channels[0];
        assert_eq!(channel.zello, config.channels[0].zello);
        assert!(channel.ptt_port.is_none());
        assert!(channel.output_device.is_none());
        assert_eq!(channel.input_device.as_deref(), Some("Mic USB"));
    }

    #[test]
    fn zello_rejects_duplicate_destinations_and_malformed_networks() {
        let mut config = AppConfig::default();
        for (name, channel) in [("Móviles", "General"), ("Guardia", "Comandancia")] {
            config.channels.push(CommunicationChannel {
                name: name.into(),
                zello: Some(ZelloConfig {
                    network: "CBT".into(),
                    username: "Central".into(),
                    channel: channel.into(),
                }),
                ptt_port: None,
                ..Default::default()
            });
        }
        assert!(config.validate_channels().is_ok());
        let second = config.channels[2].zello.as_mut().unwrap();
        second.network = "cbt".into();
        second.username = "Otro".into();
        second.channel = "GENERAL".into();
        assert!(config.validate_channels().unwrap_err().contains("repetido"));
        let second = config.channels[2].zello.as_mut().unwrap();
        for invalid in [
            "",
            "https://ejemplo",
            "cbt/extra",
            "cbt?otra",
            "..",
            "a b",
            "cbt#",
        ] {
            second.network = invalid.into();
            assert!(second.validate().is_err());
        }
        second.network = "cbt-sur".into();
        second.username.clear();
        assert!(second.validate().is_err());
        second.username = "Central".into();
        second.channel = " ".into();
        assert!(second.validate().is_err());
    }

    #[test]
    fn configured_channels_take_priority_over_legacy_fields() {
        let mut config = AppConfig::default();
        config.channels[0].ptt_port = Some("COM9".into());
        config.ensure_channels();
        assert_eq!(config.channels[0].ptt_port.as_deref(), Some("COM9"));
        let roundtrip: AppConfig =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(roundtrip.channels[0].id, config.channels[0].id);
    }

    #[test]
    fn default_serial_port_is_platform_specific_and_preserves_explicit_ports() {
        let cfg = AppConfig::default();
        let expected = if cfg!(windows) { Some("COM4") } else { None };
        assert_eq!(cfg.ptt_port.as_deref(), expected);
        assert_eq!(cfg.channels[0].ptt_port.as_deref(), expected);
        let mut saved: AppConfig = serde_json::from_str(r#"{"ptt_port":"/dev/ttyUSB3"}"#).unwrap();
        saved.ensure_channels();
        assert_eq!(saved.channels[0].ptt_port.as_deref(), Some("/dev/ttyUSB3"));
    }

    #[test]
    fn channel_configuration_rejects_shared_ptt_ports_case_insensitively() {
        let mut config = AppConfig::default();
        config.channels[0].ptt_port = Some("COM4".into());
        config.channels.push(CommunicationChannel {
            name: "Canal 2".into(),
            ptt_port: Some("com4".into()),
            ..Default::default()
        });
        assert!(
            config
                .validate_channels()
                .unwrap_err()
                .contains("puerto PTT")
        );
        config.channels[1].ptt_port = Some("COM5".into());
        assert!(config.validate_channels().is_ok());
        config.channels[1].name = " ".into();
        assert!(config.validate_channels().is_err());
    }

    #[test]
    fn old_button_config_defaults_to_quick_call_ii() {
        let json = r#"{
            "id":"00000000-0000-0000-0000-000000000001",
            "name":"Prueba","subtitle":"","image_path":null,"color":[1,2,3],
            "group":"Company","tone_a_hz":600.0,"tone_b_hz":700.0,
            "tone_a_ms":1000,"tone_b_ms":1000,"gap_ms":0
        }"#;
        let button: DispatchButton = serde_json::from_str(json).unwrap();
        assert_eq!(button.mode, ButtonMode::QuickCall2);
        assert!(button.audio_path.is_none());
    }
}
