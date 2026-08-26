use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonGroup {
    #[default]
    Company,
    Other,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub station_name: String,
    pub buttons: Vec<DispatchButton>,
    pub output_device: Option<String>,
    pub monitor_device: Option<String>,
    pub input_device: Option<String>,
    pub ptt_port: Option<String>,
    pub demo_mode: bool,
    pub ptt_prekey_ms: u32,
    pub master_volume: f32,
    pub microphone_volume: f32,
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
            output_device: None,
            monitor_device: None,
            input_device: None,
            ptt_port: Some("COM4".into()),
            demo_mode: false,
            ptt_prekey_ms: 300,
            master_volume: 0.7,
            microphone_volume: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
