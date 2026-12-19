//! Zello Work Channel API v1. Control messages are JSON, audio is raw Opus.
//! https://github.com/zelloptt/zello-channel-api/blob/main/API.md

use anyhow::{Context, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

pub(super) const RATE: usize = 48_000;
const FRAME_MS: u8 = 20;
pub(super) const FRAME: usize = RATE * FRAME_MS as usize / 1_000;

pub(super) fn logon(seq: u64, username: &str, password: &str, channels: &[String]) -> String {
    json!({
        "command": "logon",
        "seq": seq,
        "username": username,
        "password": password,
        "channels": channels,
        "platform_name": "CBT Dispatch Gateway",
        "platform_type": std::env::consts::OS,
        "version": env!("CARGO_PKG_VERSION"),
    })
    .to_string()
}

pub(super) fn start_stream(seq: u64, channel: &str) -> String {
    // Unlike the binary envelope, the codec header uses little-endian Hz.
    let [lo, hi] = (RATE as u16).to_le_bytes();
    json!({
        "command": "start_stream",
        "seq": seq,
        "channel": channel,
        "type": "audio",
        "codec": "opus",
        "codec_header": STANDARD.encode([lo, hi, 1, FRAME_MS]),
        "packet_duration": FRAME_MS,
    })
    .to_string()
}

pub(super) fn stop_stream(seq: u64, channel: &str, stream_id: u32) -> String {
    json!({
        "command": "stop_stream",
        "seq": seq,
        "channel": channel,
        "stream_id": stream_id,
    })
    .to_string()
}

pub(super) fn packet(stream_id: u32, opus: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(9 + opus.len());
    data.push(1); // Voice.
    data.extend_from_slice(&stream_id.to_be_bytes());
    data.extend_from_slice(&[0; 4]); // Clients always send packet_id = 0.
    data.extend_from_slice(opus);
    data
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    Reply {
        seq: u64,
        result: Result<Option<u32>, String>,
    },
    Channel {
        name: String,
        online: bool,
        error: Option<String>,
    },
    // Also emitted for incoming streams. Only a matching TX id is relevant.
    Stopped(u32),
    Disconnected,
    Other,
}

// Never put arbitrary server messages or echoed login fields in the operator log.
fn error_message(code: &str) -> &'static str {
    match code {
        "not authorized" => "Zello rechazó las credenciales",
        "not logged in" => "Sesión de Zello no iniciada",
        "not enough params" | "invalid request" | "invalid json" | "unknown command" => {
            "Solicitud de Zello no válida"
        }
        "channels limit exceeded" => "Se superó el límite de canales de Zello",
        "channel not found" => "Canal de Zello no encontrado",
        "channel is not ready" => "Canal de Zello aún sin conexión",
        "listen only connection" => "Cuenta de Zello con permiso de solo escucha",
        "busy" => "Zello está ocupado",
        "failed to start stream" => "Zello no pudo iniciar la transmisión",
        "failed to stop stream" => "Zello no pudo finalizar la transmisión",
        "failed to send data" | "invalid audio packet" => "Zello rechazó el audio",
        "internal server error" => "Error interno del servidor de Zello",
        _ => "Zello rechazó la solicitud",
    }
}

fn stream_id(value: &Value) -> anyhow::Result<u32> {
    value
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .context("Identificador de transmisión de Zello no válido")
}

pub(super) fn parse(text: &str) -> anyhow::Result<Event> {
    let msg: Value = serde_json::from_str(text).map_err(|_| anyhow!("JSON de Zello no válido"))?;
    ensure!(msg.is_object(), "Mensaje de Zello no válido");
    let error = msg["error"].as_str().filter(|s| !s.is_empty());
    match msg["command"].as_str() {
        Some("on_channel_status") => {
            let name = msg["channel"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("Estado de Zello sin canal")?;
            let online = match msg["status"].as_str() {
                Some("online") => true,
                Some("offline") => false,
                _ => bail!("Estado de canal de Zello no válido"),
            };
            let error = if msg["error_type"] == "configuration" {
                Some("Verifica el nombre del canal y los permisos de la cuenta de Zello".into())
            } else {
                error.map(|code| error_message(code).into())
            };
            Ok(Event::Channel {
                name: name.to_owned(),
                online,
                error,
            })
        }
        Some("on_stream_stop") => Ok(Event::Stopped(stream_id(&msg["stream_id"])?)),
        Some("on_error") if error == Some("server closed connection") => Ok(Event::Disconnected),
        Some("on_error") if msg["seq"].is_null() => match error {
            // The API explicitly allows this if the stream has already ended.
            Some("failed to stop stream") => Ok(Event::Other),
            _ => bail!(error_message(error.unwrap_or_default())),
        },
        // The server has its own sequence counter. An unrelated event with a
        // matching sequence number must never authorize one of our commands.
        Some(command) if command != "on_error" => Ok(Event::Other),
        _ => {
            let seq = msg["seq"]
                .as_u64()
                .context("Respuesta de Zello sin secuencia")?;
            let result = if msg["success"] == true && error.is_none() && msg["command"].is_null() {
                Ok(msg.get("stream_id").map(stream_id).transpose()?)
            } else {
                Err(error_message(error.unwrap_or_default()).to_owned())
            };
            Ok(Event::Reply { seq, result })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_logon_uses_one_session_for_all_requested_channels() {
        let channels = ["Central".to_owned(), "Compañía 2".to_owned()];
        let msg: Value = serde_json::from_str(&logon(1, "central", "a\"b", &channels)).unwrap();
        assert_eq!(msg["command"], "logon");
        assert_eq!(msg["seq"], 1);
        assert_eq!(msg["username"], "central");
        assert_eq!(msg["password"], "a\"b");
        assert_eq!(msg["channels"], json!(channels));
        assert_eq!(msg["platform_name"], "CBT Dispatch Gateway");
        assert!(msg.get("auth_token").is_none());
    }

    #[test]
    fn mono_opus_header_and_network_envelope_match_the_sent_audio() {
        let msg: Value = serde_json::from_str(&start_stream(2, "Central")).unwrap();
        assert_eq!(msg["codec"], "opus");
        assert_eq!(msg["packet_duration"], 20);
        assert_eq!(msg["codec_header"], "gLsBFA==");
        assert_eq!(FRAME, 960);
        let id = 0x1234_abcd;
        assert_eq!(
            packet(id, &[10, 11]),
            [1, 0x12, 0x34, 0xab, 0xcd, 0, 0, 0, 0, 10, 11]
        );
        let stop: Value = serde_json::from_str(&stop_stream(3, "Central", id)).unwrap();
        assert_eq!(stop["command"], "stop_stream");
        assert_eq!(stop["channel"], msg["channel"]);
        assert_eq!(stop["stream_id"], id);
    }

    #[test]
    fn replies_and_status_events_are_independent() {
        assert_eq!(
            parse(r#"{"seq":1,"success":true}"#).unwrap(),
            Event::Reply {
                seq: 1,
                result: Ok(None)
            }
        );
        assert_eq!(
            parse(r#"{"command":"on_channel_status","seq":2,"channel":"A","status":"online"}"#)
                .unwrap(),
            Event::Channel {
                name: "A".into(),
                online: true,
                error: None
            }
        );
        assert_eq!(
            parse(r#"{"seq":2,"success":true,"stream_id":42}"#).unwrap(),
            Event::Reply {
                seq: 2,
                result: Ok(Some(42))
            }
        );
        assert_eq!(
            parse(r#"{"command":"on_stream_stop","stream_id":42}"#).unwrap(),
            Event::Stopped(42)
        );
        assert_eq!(
            parse(r#"{"command":"on_error","error":"server closed connection"}"#).unwrap(),
            Event::Disconnected
        );
        assert!(parse(r#"{"seq":2,"success":true,"stream_id":4294967296}"#).is_err());
    }

    #[test]
    fn rejected_requests_never_expose_raw_server_data() {
        let event = parse(r#"{"seq":2,"error":"secret-data"}"#).unwrap();
        let Event::Reply {
            seq: 2,
            result: Err(message),
        } = event
        else {
            panic!("Expected a rejected command")
        };
        assert!(!message.contains("secret-data"));
        let error = parse(r#"{"command":"on_error","error":"secret-data"}"#).unwrap_err();
        assert!(!error.to_string().contains("secret-data"));
        assert!(matches!(
            parse(r#"{"command":"on_channel_status","channel":"A","status":"offline","error_type":"configuration"}"#).unwrap(),
            Event::Channel { online: false, error: Some(_), .. }
        ));
    }
}
