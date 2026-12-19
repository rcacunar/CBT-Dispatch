use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use parking_lot::Mutex;
use serialport::SerialPort;
use uuid::Uuid;

use crate::{
    model::{AppConfig, ButtonMode, CommunicationChannel, DispatchButton},
    storage, zello,
    zello::{TxState, Zello},
};

const PHASE_IDLE: u8 = 0;
const PHASE_TONES: u8 = 1;
const PHASE_MICROPHONE: u8 = 2;
const DEVICE_ID_PREFIX: &str = "cpal-id:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceChoice {
    pub key: String,
    pub label: String,
}

#[derive(Clone)]
struct Segment {
    frequency: f32,
    samples: usize,
    audio: Option<Arc<Vec<f32>>>,
    completes_button: bool,
}

struct OutputState {
    segments: Vec<Segment>,
    segment: usize,
    position: usize,
    phase_radians: f32,
    tone_volume: f32,
    microphone_volume: f32,
    microphone_started: bool,
    completed_buttons: usize,
    mic_queue: Arc<Mutex<VecDeque<f32>>>,
    open_microphone: bool,
}

struct MicTarget {
    output_rate: usize,
    accumulator: usize,
    queue: Arc<Mutex<VecDeque<f32>>>,
}

struct MicFanout {
    input_rate: usize,
    input_channels: usize,
    targets: Vec<MicTarget>,
}

/// Owned settings snapshot: changing the editor cannot reroute an active transmission.
pub struct TransmissionConfig {
    pub channels: Vec<CommunicationChannel>,
    pub monitor_device: Option<String>,
    pub demo_mode: bool,
    pub prekey_ms: u32,
    pub tone_volume: f32,
    pub microphone_volume: f32,
}

#[derive(Default)]
struct OutputProgress {
    phase: AtomicU8,
    completed_buttons: AtomicUsize,
}

struct DigitalOutput {
    id: Uuid,
    name: String,
    progress: Arc<OutputProgress>,
    tx: zello::Transmission,
}

enum Destination {
    Physical(Device),
    Digital(Uuid, String, zello::Target),
}

impl OutputState {
    fn prepare(
        selected: &[DispatchButton],
        settings: &TransmissionConfig,
        rate: usize,
        open_microphone: bool,
        use_ptt: bool,
    ) -> Result<Self> {
        Ok(Self {
            segments: button_segments(
                selected,
                rate,
                if use_ptt { settings.prekey_ms } else { 0 },
            )?,
            segment: 0,
            position: 0,
            phase_radians: 0.0,
            tone_volume: settings.tone_volume.clamp(0.0, 1.0) * 0.45,
            microphone_volume: settings.microphone_volume.clamp(0.0, 2.0),
            microphone_started: false,
            completed_buttons: 0,
            mic_queue: Arc::new(Mutex::new(VecDeque::with_capacity(rate))),
            open_microphone,
        })
    }
}

trait PttControl {
    fn set_dtr(&mut self, active: bool) -> Result<()>;
    fn set_rts(&mut self, active: bool) -> Result<()>;
}

struct SerialPtt(Box<dyn SerialPort>);

impl PttControl for SerialPtt {
    fn set_dtr(&mut self, active: bool) -> Result<()> {
        self.0.write_data_terminal_ready(active)?;
        Ok(())
    }
    fn set_rts(&mut self, active: bool) -> Result<()> {
        self.0.write_request_to_send(active)?;
        Ok(())
    }
}

/// Own the port before asserting lines: every partial failure releases RTS/DTR.
struct KeyedPort(Box<dyn PttControl>);

impl Drop for KeyedPort {
    fn drop(&mut self) {
        let _ = self.0.set_rts(false);
        let _ = self.0.set_dtr(false);
    }
}

fn key_ports(
    names: &[String],
    mut open: impl FnMut(&str) -> Result<Box<dyn PttControl>>,
) -> Result<Vec<KeyedPort>> {
    let mut ports = Vec::new();
    for name in names {
        let port = open(name).with_context(|| format!("No se pudo abrir el puerto PTT {name}"))?;
        let mut guard = KeyedPort(port);
        guard
            .0
            .set_dtr(false)
            .with_context(|| format!("No se pudo desactivar DTR en {name}"))?;
        guard
            .0
            .set_rts(true)
            .with_context(|| format!("No se pudo activar RTS en {name}"))?;
        ports.push(guard);
    }
    Ok(ports)
}

pub struct AudioEngine {
    output_streams: Vec<Stream>,
    input_streams: Vec<Stream>,
    serial: Vec<KeyedPort>,
    transmitting: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    progress: Vec<Arc<OutputProgress>>,
    open_microphone: bool,
    zello: Zello,
    digital: Vec<DigitalOutput>,
    skipped: Vec<String>,
    has_radio: bool,
    demo: bool,
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            output_streams: vec![],
            input_streams: vec![],
            serial: vec![],
            transmitting: Arc::new(AtomicBool::new(false)),
            error: Arc::new(Mutex::new(None)),
            progress: vec![],
            open_microphone: false,
            zello: Zello::default(),
            digital: Vec::new(),
            skipped: Vec::new(),
            has_radio: false,
            demo: false,
        }
    }

    pub fn configure_zello(
        &mut self,
        config: &AppConfig,
        passwords: &HashMap<(String, String), String>,
    ) {
        self.digital.clear();
        self.skipped.clear();
        self.zello.configure(config, passwords);
    }

    pub fn zello_status(&self, id: Uuid) -> (String, bool) {
        if !self.demo
            && let Some(out) = self.digital.iter().find(|out| out.id == id)
        {
            match out.tx.state() {
                TxState::Pending => return ("Iniciando".into(), false),
                TxState::Live => return ("TX".into(), false),
                _ => (),
            }
        }
        self.zello.status(id)
    }

    pub fn zello_detail(&self, id: Uuid) -> Option<String> {
        self.zello.detail(id)
    }

    pub fn zello_warning(&self) -> Option<String> {
        let mut errors = self.skipped.clone();
        for out in &self.digital {
            if let TxState::Failed(reason) = out.tx.state() {
                errors.push(format!("{} · {reason}", out.name));
            }
        }
        (!errors.is_empty()).then(|| format!("Zello · envío incompleto en {}", errors.join(" / ")))
    }

    pub fn output_devices() -> Vec<AudioDeviceChoice> {
        device_choices(false)
    }
    pub fn input_devices() -> Vec<AudioDeviceChoice> {
        device_choices(true)
    }
    pub fn serial_ports() -> Vec<String> {
        let mut ports: Vec<_> = serialport::available_ports()
            .map(|p| p.into_iter().map(|p| p.port_name).collect())
            .unwrap_or_default();
        ports.sort();
        ports
    }
    pub fn is_transmitting(&self) -> bool {
        self.transmitting.load(Ordering::Relaxed)
    }
    pub fn needs_polling(&self) -> bool {
        !self.output_streams.is_empty()
            || !self.input_streams.is_empty()
            || !self.serial.is_empty()
            || (!self.digital.is_empty() && self.is_transmitting())
    }
    pub fn take_error(&mut self) -> Option<String> {
        let error = self.error.lock().take();
        if error.is_some() {
            self.stop();
        }
        error
    }
    pub fn completed_buttons(&self) -> usize {
        // The local monitor alone cannot confirm a dispatch to a remote channel.
        if !self.has_radio
            && !self.digital.is_empty()
            && self
                .digital
                .iter()
                .all(|out| matches!(out.tx.state(), TxState::Failed(_) | TxState::Cancelled))
        {
            return 0;
        }
        // A card remains selected until every output has completed its pair/audio.
        self.progress
            .iter()
            .map(|p| p.completed_buttons.load(Ordering::Relaxed))
            .chain(self.digital.iter().filter_map(|out| match out.tx.state() {
                TxState::Pending => Some(0),
                TxState::Live | TxState::Finished => {
                    Some(out.progress.completed_buttons.load(Ordering::Relaxed))
                }
                _ => None,
            }))
            .min()
            .unwrap_or(0)
    }
    pub fn phase_label(&self) -> &'static str {
        if !self.is_transmitting() {
            return "LISTO";
        }
        if !self.has_radio
            && self
                .digital
                .iter()
                .any(|out| matches!(out.tx.state(), TxState::Pending))
            && !self
                .digital
                .iter()
                .any(|out| matches!(out.tx.state(), TxState::Live))
        {
            return "INICIANDO ZELLO";
        }
        let has_phase = |phase| {
            self.progress
                .iter()
                .any(|p| p.phase.load(Ordering::Relaxed) == phase)
                || self.digital.iter().any(|out| {
                    matches!(out.tx.state(), TxState::Live | TxState::Pending)
                        && out.progress.phase.load(Ordering::Relaxed) == phase
                })
        };
        if has_phase(PHASE_TONES) {
            "ENVIANDO TONOS"
        } else if has_phase(PHASE_MICROPHONE) {
            "MICRÓFONO ABIERTO"
        } else {
            "FINALIZANDO"
        }
    }

    pub fn stop(&mut self) {
        self.transmitting.store(false, Ordering::Relaxed);
        for out in &self.digital {
            if out.tx.cancel() {
                self.skipped.push(format!(
                    "{} · se cortó antes de que Zello autorizara la transmisión",
                    out.name
                ));
            }
        }
        self.input_streams.clear();
        self.output_streams.clear();
        self.serial.clear();
        for progress in &self.progress {
            progress.phase.store(PHASE_IDLE, Ordering::Relaxed);
        }
    }

    pub fn start_transmission(
        &mut self,
        selected: &[DispatchButton],
        settings: TransmissionConfig,
    ) -> Result<()> {
        self.stop();
        self.error.lock().take();
        self.progress.clear();
        if selected.is_empty() {
            return Err(anyhow!("Selecciona al menos un despacho"));
        }
        let result = self.start_inner(selected, settings, true, true);
        if result.is_err() {
            self.stop();
        }
        result
    }

    pub fn play_buttons(
        &mut self,
        selected: &[DispatchButton],
        settings: TransmissionConfig,
        activate_ptt: bool,
    ) -> Result<()> {
        self.stop();
        self.error.lock().take();
        self.progress.clear();
        if selected.is_empty() {
            return Err(anyhow!("Selecciona al menos un botón"));
        }
        let result = self.start_inner(selected, settings, false, activate_ptt);
        if result.is_err() {
            self.stop();
        }
        result
    }

    pub fn finish_if_complete(&mut self) {
        if self.error.lock().is_some() || (!self.is_transmitting() && self.needs_polling()) {
            self.stop();
            return;
        }
        if !self.is_transmitting() {
            return;
        }
        let digital_active = self
            .digital
            .iter()
            .any(|out| matches!(out.tx.state(), TxState::Pending | TxState::Live));
        if !self.has_radio
            && !self.digital.is_empty()
            && !digital_active
            && !self
                .digital
                .iter()
                .any(|out| matches!(out.tx.state(), TxState::Finished))
        {
            *self.error.lock() = Some("No queda ningún canal Zello transmitiendo".into());
            self.stop();
        } else if !self.open_microphone
            && (self.progress.is_empty() || outputs_finished(&self.progress))
        {
            // A pending network response must never extend the RF carrier.
            self.serial.clear();
            if !digital_active {
                self.stop();
            }
        }
    }

    pub fn start_push_to_talk(&mut self, settings: TransmissionConfig) -> Result<()> {
        self.stop();
        self.error.lock().take();
        self.progress.clear();
        let result = self.start_inner(&[], settings, true, true);
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn start_inner(
        &mut self,
        selected: &[DispatchButton],
        settings: TransmissionConfig,
        open_microphone: bool,
        use_ptt: bool,
    ) -> Result<()> {
        self.digital.clear();
        self.skipped.clear();
        self.demo = settings.demo_mode;
        self.has_radio = settings
            .channels
            .iter()
            .any(|channel| channel.zello.is_none());
        // A network worker finishing the previous press must never see a new TX flag.
        self.transmitting = Arc::new(AtomicBool::new(false));
        self.error = Arc::new(Mutex::new(None));
        if settings.channels.is_empty() {
            return Err(anyhow!("Selecciona al menos un canal"));
        }
        self.open_microphone = open_microphone;
        let host = cpal::default_host();
        let mut outputs = Vec::new();
        let mut bindings = Vec::new();
        // Physical IDs distinguish identical USB cards and deduplicate shared inputs.
        let mut inputs: HashMap<String, (Device, Vec<MicTarget>)> = HashMap::new();
        let mut first_input = None;
        for channel in &settings.channels {
            let destination = if channel.zello.is_some() {
                match self.zello.prepare(channel, settings.demo_mode) {
                    Ok(target) => Destination::Digital(channel.id, channel.name.clone(), target),
                    Err(err) => {
                        self.skipped.push(format!("{} · {err}", channel.name));
                        continue;
                    }
                }
            } else {
                let output = find_output(&host, channel.output_device.as_deref())
                    .map_err(|error| anyhow!("Salida de '{}': {error}", channel.name))?;
                bindings.push((device_key(&output)?, channel.ptt_port.clone()));
                Destination::Physical(output)
            };
            let input_name = if open_microphone {
                let input = find_input(&host, channel.input_device.as_deref())
                    .map_err(|error| anyhow!("Micrófono de '{}': {error}", channel.name))?;
                let name = device_key(&input)?;
                inputs
                    .entry(name.clone())
                    .or_insert_with(|| (input, Vec::new()));
                Some(name)
            } else {
                None
            };
            if outputs.is_empty() {
                first_input = input_name.clone();
            }
            outputs.push((destination, input_name));
        }
        if outputs.is_empty() {
            return Err(anyhow!(
                "Ningún canal Zello disponible. {}",
                self.skipped.join(" / ")
            ));
        }
        // Include actual default-device resolution, not only the configured names.
        validate_route_bindings(&bindings, use_ptt && !settings.demo_mode)?;
        if let Some(name) = settings.monitor_device.as_deref() {
            let monitor = find_named_device(&host, name, false)
                .map_err(|error| anyhow!("Monitor: {error}"))?;
            let monitor_key = device_key(&monitor)?;
            if !bindings.iter().any(|(output, _)| output == &monitor_key) {
                outputs.push((Destination::Physical(monitor), first_input));
            }
        }

        // Build every stream and load WAVs before asserting any radio PTT line.
        let mut digital = Vec::new();
        for (destination, input_name) in outputs {
            let supported = match &destination {
                Destination::Physical(device) => Some(device.default_output_config()?),
                Destination::Digital(..) => None,
            };
            let rate = supported
                .as_ref()
                .map_or(zello::RATE, |c| c.sample_rate() as usize);
            let state = OutputState::prepare(selected, &settings, rate, open_microphone, use_ptt)?;
            let queue = state.mic_queue.clone();
            let progress = Arc::new(OutputProgress {
                phase: AtomicU8::new(PHASE_TONES),
                completed_buttons: AtomicUsize::new(0),
            });
            match destination {
                Destination::Physical(device) => {
                    let supported = supported.unwrap();
                    self.output_streams.push(build_output(
                        &device,
                        supported.config(),
                        supported.sample_format(),
                        rate,
                        state,
                        self.transmitting.clone(),
                        progress.clone(),
                        self.error.clone(),
                    )?);
                    self.progress.push(progress);
                }
                Destination::Digital(id, name, target) => {
                    digital.push((id, name, target, state, progress));
                }
            }
            if let Some(name) = input_name {
                inputs.get_mut(&name).unwrap().1.push(MicTarget {
                    output_rate: rate,
                    accumulator: 0,
                    queue,
                });
            }
        }
        for (_, (input, targets)) in inputs {
            let supported = input.default_input_config()?;
            let format = supported.sample_format();
            let config = supported.config();
            let fanout = MicFanout {
                input_rate: config.sample_rate as usize,
                input_channels: config.channels as usize,
                targets,
            };
            self.input_streams.push(build_input(
                &input,
                config,
                format,
                fanout,
                Arc::clone(&self.transmitting),
                Arc::clone(&self.error),
            )?);
        }
        if let Some(message) = self.error.lock().as_ref() {
            return Err(anyhow!(message.clone()));
        }
        if use_ptt && !settings.demo_mode {
            let names: Vec<String> = bindings
                .iter()
                .filter_map(|(_, port)| port.clone())
                .collect();
            self.serial = key_ports(&names, |name| {
                let port = serialport::new(name, 9_600)
                    .timeout(Duration::from_millis(250))
                    .open()?;
                Ok(Box::new(SerialPtt(port)))
            })?;
        }
        {
            let error = self.error.lock();
            if let Some(message) = error.as_ref() {
                return Err(anyhow!(message.clone()));
            }
            self.transmitting.store(true, Ordering::Relaxed);
        }
        for stream in &self.input_streams {
            stream.play()?;
        }
        for stream in &self.output_streams {
            stream.play()?;
        }
        for (id, name, target, state, progress) in digital {
            let state = Arc::new(Mutex::new(state));
            let flag = self.transmitting.clone();
            let phase = progress.clone();
            let result = target.start(move |samples| {
                fill_output(samples, 1, zello::RATE, &state, &flag, &phase);
                !flag.load(Ordering::Relaxed) || phase.phase.load(Ordering::Relaxed) == PHASE_IDLE
            });
            match result {
                Ok(tx) => self.digital.push(DigitalOutput {
                    id,
                    name,
                    progress,
                    tx,
                }),
                Err(error) => self.skipped.push(format!("{name} · {error}")),
            }
        }
        if !self.has_radio && self.digital.is_empty() {
            return Err(anyhow!("No se pudo iniciar Zello Work"));
        }
        Ok(())
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn outputs_finished(progress: &[Arc<OutputProgress>]) -> bool {
    !progress.is_empty()
        && progress
            .iter()
            .all(|p| p.phase.load(Ordering::Relaxed) == PHASE_IDLE)
}

fn validate_route_bindings(bindings: &[(String, Option<String>)], use_ptt: bool) -> Result<()> {
    let mut outputs = HashSet::new();
    let mut ports = HashSet::new();
    for (output, port) in bindings {
        if !outputs.insert(output) {
            return Err(anyhow!(
                "Dos canales seleccionados usan la misma salida de audio; elige una salida distinta para cada canal"
            ));
        }
        if use_ptt && let Some(port) = port {
            if port.trim().is_empty() {
                return Err(anyhow!("Hay un puerto PTT vacío"));
            }
            if !ports.insert(port.trim().to_lowercase()) {
                return Err(anyhow!(
                    "El puerto PTT '{port}' está seleccionado por más de un canal"
                ));
            }
        }
    }
    Ok(())
}

fn device_name(device: &Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}

fn device_key(device: &Device) -> Result<String> {
    Ok(format!(
        "{DEVICE_ID_PREFIX}{}",
        device
            .id()
            .context("No se pudo identificar el dispositivo de audio")?
    ))
}

fn device_choices(input: bool) -> Vec<AudioDeviceChoice> {
    let host = cpal::default_host();
    let devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    };
    let entries = devices
        .map(|devices| {
            devices
                .filter_map(|device| Some((device_key(&device).ok()?, device_name(&device)?)))
                .collect()
        })
        .unwrap_or_default();
    choices_for_devices(entries)
}

fn choices_for_devices(mut entries: Vec<(String, String)>) -> Vec<AudioDeviceChoice> {
    entries.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut seen = HashSet::new();
    entries.retain(|(key, _)| seen.insert(key.clone()));
    let mut counts = HashMap::new();
    for (_, name) in &entries {
        *counts.entry(name.clone()).or_insert(0) += 1;
    }
    let mut positions = HashMap::new();
    entries
        .into_iter()
        .map(|(key, name)| {
            let label = if counts[&name] > 1 {
                let position = positions.entry(name.clone()).or_insert(0);
                *position += 1;
                format!("{name} (interfaz {position})")
            } else {
                name
            };
            AudioDeviceChoice { key, label }
        })
        .collect()
}

/// Plain names remain compatible only when they identify one physical device.
fn select_named_device<T>(
    requested: &str,
    candidates: impl IntoIterator<Item = (String, String, T)>,
) -> Result<T> {
    let by_id = requested.starts_with(DEVICE_ID_PREFIX);
    let mut seen = HashSet::new();
    let mut matching = candidates.into_iter().filter(|(key, name, _)| {
        seen.insert(key.clone())
            && if by_id {
                key == requested
            } else {
                name == requested
            }
    });
    let Some((_, _, device)) = matching.next() else {
        return Err(anyhow!(
            "El dispositivo de audio configurado no está disponible; vuelve a seleccionarlo en Configuración"
        ));
    };
    if matching.next().is_some() {
        return Err(anyhow!(
            "Hay varias interfaces llamadas '{requested}'; vuelve a seleccionar la interfaz en Configuración"
        ));
    }
    Ok(device)
}

fn find_named_device(host: &cpal::Host, name: &str, input: bool) -> Result<Device> {
    let devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .context("No se pudieron enumerar los dispositivos de audio")?;
    select_named_device(
        name,
        devices
            .filter_map(|device| Some((device_key(&device).ok()?, device_name(&device)?, device))),
    )
}

fn resolve_device<T>(
    name: Option<&str>,
    named: impl FnOnce(&str) -> Result<T>,
    default: impl FnOnce() -> Option<T>,
) -> Result<T> {
    match name {
        Some(name) => named(name),
        None => default().context("No hay un dispositivo de audio predeterminado disponible"),
    }
}

fn find_output(host: &cpal::Host, name: Option<&str>) -> Result<Device> {
    resolve_device(
        name,
        |name| find_named_device(host, name, false),
        || host.default_output_device(),
    )
}
fn find_input(host: &cpal::Host, name: Option<&str>) -> Result<Device> {
    resolve_device(
        name,
        |name| find_named_device(host, name, true),
        || host.default_input_device(),
    )
}

fn button_segments(
    selected: &[DispatchButton],
    rate: usize,
    prekey_ms: u32,
) -> Result<Vec<Segment>> {
    let mut out = vec![Segment {
        frequency: 0.0,
        samples: rate * prekey_ms as usize / 1000,
        audio: None,
        completes_button: false,
    }];
    for button in selected {
        if button.mode == ButtonMode::Audio {
            let stored = button.audio_path.as_deref().ok_or_else(|| {
                anyhow!("El botón '{}' no tiene un audio configurado", button.name)
            })?;
            let samples = load_wav(stored, rate)
                .with_context(|| format!("No se pudo cargar el audio de '{}'", button.name))?;
            let len = samples.len();
            out.push(Segment {
                frequency: 0.0,
                samples: len,
                audio: Some(Arc::new(samples)),
                completes_button: true,
            });
            out.push(Segment {
                frequency: 0.0,
                samples: rate / 5,
                audio: None,
                completes_button: false,
            });
            continue;
        }
        out.push(Segment {
            frequency: button.tone_a_hz,
            samples: rate * button.tone_a_ms as usize / 1000,
            audio: None,
            completes_button: false,
        });
        if button.gap_ms > 0 {
            out.push(Segment {
                frequency: 0.0,
                samples: rate * button.gap_ms as usize / 1000,
                audio: None,
                completes_button: false,
            });
        }
        out.push(Segment {
            frequency: button.tone_b_hz,
            samples: rate * button.tone_b_ms as usize / 1000,
            audio: None,
            completes_button: true,
        });
        out.push(Segment {
            frequency: 0.0,
            samples: rate / 5,
            audio: None,
            completes_button: false,
        });
    }
    Ok(out)
}

fn load_wav(stored_path: &str, output_rate: usize) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(storage::resolve_path(stored_path))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int if spec.bits_per_sample <= 16 => reader
            .samples::<i16>()
            .map(|s| s.map(|v| v as f32 / i16::MAX as f32))
            .collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => reader
            .samples::<i32>()
            .map(|s| s.map(|v| v as f32 / ((1_i64 << (spec.bits_per_sample - 1)) - 1) as f32))
            .collect::<Result<_, _>>()?,
    };
    let mono: Vec<f32> = raw
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    if spec.sample_rate as usize == output_rate {
        return Ok(mono);
    }
    let output_len = mono.len() * output_rate / spec.sample_rate as usize;
    Ok((0..output_len)
        .map(|i| {
            let source = i as f64 * spec.sample_rate as f64 / output_rate as f64;
            let a = source.floor() as usize;
            let b = (a + 1).min(mono.len().saturating_sub(1));
            let mix = (source - a as f64) as f32;
            mono.get(a).copied().unwrap_or(0.0) * (1.0 - mix)
                + mono.get(b).copied().unwrap_or(0.0) * mix
        })
        .collect())
}

fn build_output(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    rate: usize,
    state: OutputState,
    transmitting: Arc<AtomicBool>,
    progress: Arc<OutputProgress>,
    error: Arc<Mutex<Option<String>>>,
) -> Result<Stream> {
    let channels = config.channels as usize;
    let state = Arc::new(Mutex::new(state));
    let error_transmitting = Arc::clone(&transmitting);
    let device_label = device_name(device).unwrap_or_else(|| "salida".into());
    let err = move |e| {
        record_stream_error(
            &error,
            &error_transmitting,
            format!("Error en salida de audio '{device_label}': {e}"),
        );
    };
    Ok(match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |d: &mut [f32], _| {
                fill_output(d, channels, rate, &state, &transmitting, &progress)
            },
            err,
            None,
        )?,
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |d: &mut [i16], _| {
                let mut b = vec![0.0; d.len()];
                fill_output(&mut b, channels, rate, &state, &transmitting, &progress);
                for (o, v) in d.iter_mut().zip(b) {
                    *o = (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                }
            },
            err,
            None,
        )?,
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |d: &mut [u16], _| {
                let mut b = vec![0.0; d.len()];
                fill_output(&mut b, channels, rate, &state, &transmitting, &progress);
                for (o, v) in d.iter_mut().zip(b) {
                    *o = ((v.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                }
            },
            err,
            None,
        )?,
        other => return Err(anyhow!("Formato de salida no soportado: {other:?}")),
    })
}

fn fill_output(
    data: &mut [f32],
    channels: usize,
    rate: usize,
    state: &Arc<Mutex<OutputState>>,
    transmitting: &Arc<AtomicBool>,
    progress: &Arc<OutputProgress>,
) {
    if !transmitting.load(Ordering::Relaxed) {
        data.fill(0.0);
        return;
    }
    let mut s = state.lock();
    for frame in data.chunks_mut(channels) {
        while s.segment < s.segments.len() && s.position >= s.segments[s.segment].samples {
            if s.segments[s.segment].completes_button {
                s.completed_buttons += 1;
                progress
                    .completed_buttons
                    .store(s.completed_buttons, Ordering::Relaxed);
            }
            s.segment += 1;
            s.position = 0;
            s.phase_radians = 0.0;
        }
        let value = if s.segment < s.segments.len() {
            let segment = s.segments[s.segment].clone();
            let edge = (rate / 100).max(1);
            let fade = (s
                .position
                .min(segment.samples.saturating_sub(s.position))
                .min(edge) as f32
                / edge as f32)
                .clamp(0.0, 1.0);
            let value = if let Some(audio) = &segment.audio {
                audio.get(s.position).copied().unwrap_or(0.0) * s.tone_volume
            } else if segment.frequency > 0.0 {
                s.phase_radians.sin() * s.tone_volume * fade
            } else {
                0.0
            };
            s.phase_radians = (s.phase_radians + TAU * segment.frequency / rate as f32) % TAU;
            s.position += 1;
            value
        } else if s.open_microphone {
            if !s.microphone_started {
                s.mic_queue.lock().clear();
                s.microphone_started = true;
                progress.phase.store(PHASE_MICROPHONE, Ordering::Relaxed);
            }
            let mic = s.mic_queue.lock().pop_front().unwrap_or(0.0);
            mic * s.microphone_volume
        } else {
            // This callback only completes its own output. The engine releases
            // all radios after the slowest output has completed its sequence.
            progress.phase.store(PHASE_IDLE, Ordering::Relaxed);
            0.0
        };
        frame.fill(value);
    }
}

fn build_input(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    fanout: MicFanout,
    transmitting: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
) -> Result<Stream> {
    let fanout = Arc::new(Mutex::new(fanout));
    let device_label = device_name(device).unwrap_or_else(|| "entrada".into());
    let err = move |e| {
        record_stream_error(
            &error,
            &transmitting,
            format!("Error en micrófono '{device_label}': {e}"),
        );
    };
    Ok(match format {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |d: &[f32], _| push_microphone(d, &fanout),
            err,
            None,
        )?,
        SampleFormat::I16 => device.build_input_stream(
            config,
            move |d: &[i16], _| {
                let b: Vec<f32> = d.iter().map(|v| *v as f32 / i16::MAX as f32).collect();
                push_microphone(&b, &fanout);
            },
            err,
            None,
        )?,
        SampleFormat::U16 => device.build_input_stream(
            config,
            move |d: &[u16], _| {
                let b: Vec<f32> = d
                    .iter()
                    .map(|v| *v as f32 / u16::MAX as f32 * 2.0 - 1.0)
                    .collect();
                push_microphone(&b, &fanout);
            },
            err,
            None,
        )?,
        other => return Err(anyhow!("Formato de micrófono no soportado: {other:?}")),
    })
}

fn record_stream_error(
    error: &Arc<Mutex<Option<String>>>,
    transmitting: &Arc<AtomicBool>,
    message: String,
) {
    log::error!("{message}");
    let mut first_error = error.lock();
    first_error.get_or_insert(message);
    transmitting.store(false, Ordering::Relaxed);
}

fn push_microphone(data: &[f32], fanout: &Arc<Mutex<MicFanout>>) {
    let mut f = fanout.lock();
    let channels = f.input_channels.max(1);
    let input_rate = f.input_rate;
    for frame in data.chunks(channels) {
        let sample = frame.iter().sum::<f32>() / frame.len() as f32;
        for target in &mut f.targets {
            target.accumulator += target.output_rate;
            while target.accumulator >= input_rate {
                target.accumulator -= input_rate;
                let mut q = target.queue.lock();
                if q.len() >= target.output_rate * 2 {
                    q.pop_front();
                }
                q.push_back(sample);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(segments: Vec<Segment>, open_microphone: bool) -> Arc<Mutex<OutputState>> {
        Arc::new(Mutex::new(OutputState {
            segments,
            segment: 0,
            position: 0,
            phase_radians: 0.0,
            tone_volume: 0.315,
            microphone_volume: 1.0,
            microphone_started: false,
            completed_buttons: 0,
            mic_queue: Arc::new(Mutex::new(VecDeque::new())),
            open_microphone,
        }))
    }

    fn progress() -> Arc<OutputProgress> {
        Arc::new(OutputProgress {
            phase: AtomicU8::new(PHASE_TONES),
            completed_buttons: AtomicUsize::new(0),
        })
    }

    fn mobile() -> CommunicationChannel {
        CommunicationChannel {
            name: "Móviles".into(),
            zello: Some(crate::model::ZelloConfig {
                network: "ensayo".into(),
                username: "gateway".into(),
                channel: "General".into(),
            }),
            // Even stale values in a hand-edited file must be ignored.
            ptt_port: Some("COM_NO_USAR".into()),
            output_device: Some("cpal-id:no-existe".into()),
            input_device: Some("cpal-id:no-existe".into()),
            ..Default::default()
        }
    }

    fn settings(channel: CommunicationChannel) -> TransmissionConfig {
        TransmissionConfig {
            channels: vec![channel],
            monitor_device: None,
            demo_mode: true,
            prekey_ms: 300,
            tone_volume: 0.7,
            microphone_volume: 1.0,
        }
    }

    #[test]
    fn zello_only_demo_completes_without_a_sound_card_port_or_network() {
        let mut engine = AudioEngine::new();
        let mut config = AppConfig::default();
        config.demo_mode = true;
        config.channels = vec![mobile()];
        engine.configure_zello(&config, &HashMap::new());
        let button = DispatchButton {
            tone_a_ms: 40,
            tone_b_ms: 40,
            ..Default::default()
        };
        engine
            .play_buttons(&[button], settings(config.channels[0].clone()), false)
            .unwrap();
        assert!(engine.output_streams.is_empty() && engine.input_streams.is_empty());
        assert!(engine.serial.is_empty() && engine.needs_polling());
        let start = std::time::Instant::now();
        while engine.is_transmitting() && start.elapsed() < Duration::from_secs(3) {
            engine.finish_if_complete();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(engine.completed_buttons(), 1);
        assert!(!engine.is_transmitting() && !engine.needs_polling());
        assert!(engine.zello_warning().is_none());
    }

    #[test]
    fn offline_zello_only_fails_before_opening_any_device() {
        let mut engine = AudioEngine::new();
        let mut config = AppConfig::default();
        config.channels = vec![mobile()];
        engine.configure_zello(&config, &HashMap::new());
        let mut tx = settings(config.channels[0].clone());
        tx.demo_mode = false;
        assert!(
            engine
                .start_push_to_talk(tx)
                .unwrap_err()
                .to_string()
                .contains("contraseña")
        );
        assert!(!engine.needs_polling());
        assert!(!engine.is_transmitting());
        assert!(engine.zello_warning().unwrap().contains("Móviles"));
    }

    #[test]
    fn radio_and_zello_render_identical_qcii_wav_and_shared_voice_before_encoding() {
        let path = std::env::temp_dir().join(format!("cbt-{}.wav", Uuid::new_v4()));
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 24_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..2400 {
            writer.write_sample(8192_i16).unwrap();
        }
        writer.finalize().unwrap();
        let buttons = [
            DispatchButton::default(),
            DispatchButton {
                mode: ButtonMode::Audio,
                audio_path: Some(path.to_string_lossy().into_owned()),
                ..Default::default()
            },
        ];
        let settings = settings(mobile());
        let live = Arc::new(AtomicBool::new(true));
        let mut results = Vec::new();
        for (rate, size) in [(48_000, 512), (48_000, 256), (zello::RATE, 960)] {
            let state = OutputState::prepare(&buttons, &settings, rate, true, true).unwrap();
            let queue = state.mic_queue.clone();
            let state = Arc::new(Mutex::new(state));
            let progress = progress();
            // 300 ms pre-key, 1 s A, 1 s B, 200 ms, 100 ms WAV, 200 ms.
            let mut audio = vec![0.0; rate * 28 / 10 + 1];
            for chunk in audio.chunks_mut(size) {
                fill_output(chunk, 1, rate, &state, &live, &progress);
            }
            assert_eq!(progress.completed_buttons.load(Ordering::Relaxed), 2);
            assert_eq!(progress.phase.load(Ordering::Relaxed), PHASE_MICROPHONE);
            queue.lock().extend([0.3, -0.2]);
            let mut voice = [0.0; 2];
            fill_output(&mut voice, 1, rate, &state, &live, &progress);
            assert_eq!(voice, [0.3, -0.2]);
            assert!(audio[..14_400].iter().all(|v| *v == 0.0));
            assert!(audio[14_400..62_400].iter().any(|v| *v > 0.3));
            assert!(audio[62_400..110_400].iter().any(|v| *v > 0.3));
            assert!(audio[120_000..124_800].iter().all(|v| *v > 0.07));
            results.push(audio);
        }
        std::fs::remove_file(path).unwrap();
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0], results[2]);
    }

    #[test]
    fn explicit_missing_device_never_falls_back_to_default() {
        let fallback_called = std::cell::Cell::new(false);
        let resolved = resolve_device(
            Some("cpal-id:disconnected"),
            |_| Err::<u8, _>(anyhow!("Ausente")),
            || {
                fallback_called.set(true);
                Some(1)
            },
        );
        assert!(resolved.is_err());
        assert!(!fallback_called.get());
        assert_eq!(
            resolve_device(None, |_| Err::<u8, _>(anyhow!("Ausente")), || Some(7)).unwrap(),
            7
        );
    }

    #[test]
    fn identical_usb_names_remain_distinct_routes_and_choices_by_physical_id() {
        let entries = vec![
            ("cpal-id:usb-card-2".into(), "USB Audio".into(), 2),
            ("cpal-id:usb-card-1".into(), "USB Audio".into(), 1),
        ];
        assert_eq!(
            select_named_device("cpal-id:usb-card-1", entries.clone()).unwrap(),
            1
        );
        assert_eq!(
            select_named_device("cpal-id:usb-card-2", entries.clone()).unwrap(),
            2
        );
        let choices = choices_for_devices(
            entries
                .into_iter()
                .map(|(key, name, _)| (key, name))
                .collect(),
        );
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].key, "cpal-id:usb-card-1");
        assert_eq!(choices[1].key, "cpal-id:usb-card-2");
        assert_ne!(choices[0].label, choices[1].label);
        assert!(
            validate_route_bindings(
                &[
                    (choices[0].key.clone(), Some("COM4".into())),
                    (choices[1].key.clone(), Some("COM5".into())),
                ],
                true
            )
            .is_ok()
        );
    }

    #[test]
    fn ambiguous_legacy_name_is_rejected_and_unique_legacy_name_still_works() {
        let ambiguous = select_named_device(
            "USB Audio",
            vec![
                ("cpal-id:card-1".into(), "USB Audio".into(), 1),
                ("cpal-id:card-2".into(), "USB Audio".into(), 2),
            ],
        );
        assert!(
            ambiguous
                .unwrap_err()
                .to_string()
                .contains("vuelve a seleccionar")
        );
        assert_eq!(
            select_named_device(
                "USB Audio",
                vec![("cpal-id:card-1".into(), "USB Audio".into(), 1),]
            )
            .unwrap(),
            1
        );
        assert!(
            select_named_device(
                "cpal-id:missing",
                vec![("cpal-id:card-1".into(), "USB Audio".into(), 1),]
            )
            .is_err()
        );
    }

    #[test]
    fn routing_rejects_resolved_output_collisions_and_shared_serial_ports() {
        assert!(
            validate_route_bindings(
                &[
                    ("USB radio".into(), Some("COM4".into())),
                    ("USB radio".into(), Some("COM5".into())),
                ],
                true
            )
            .is_err()
        );
        assert!(
            validate_route_bindings(
                &[
                    ("USB radio 1".into(), Some("COM4".into())),
                    ("USB radio 2".into(), Some("com4".into())),
                ],
                true
            )
            .is_err()
        );
        assert!(
            validate_route_bindings(
                &[
                    ("USB radio 1".into(), Some("COM4".into())),
                    ("USB radio 2".into(), Some("COM5".into())),
                ],
                true
            )
            .is_ok()
        );
    }

    #[test]
    fn quick_call_segments_preserve_prekey_timing_frequencies_and_gap() {
        let button = DispatchButton {
            gap_ms: 35,
            ..Default::default()
        };
        let segments = button_segments(&[button.clone()], 48_000, 300).unwrap();
        assert_eq!(
            segments.iter().map(|s| s.samples).collect::<Vec<_>>(),
            vec![14_400, 48_000, 1_680, 48_000, 9_600]
        );
        assert_eq!(segments[1].frequency, button.tone_a_hz);
        assert_eq!(segments[3].frequency, button.tone_b_hz);
        assert!(!segments[1].completes_button);
        assert!(segments[3].completes_button);
    }

    #[test]
    fn button_only_waits_for_slowest_output_before_releasing_all_radios() {
        let segments = button_segments(&[DispatchButton::default()], 1_000, 300).unwrap();
        let fast = state(segments.clone(), false);
        let slow = state(segments, false);
        let fast_progress = progress();
        let slow_progress = progress();
        let mut engine = AudioEngine::new();
        engine.progress = vec![Arc::clone(&fast_progress), Arc::clone(&slow_progress)];
        engine.transmitting.store(true, Ordering::Relaxed);
        fill_output(
            &mut vec![0.0; 2_501],
            1,
            1_000,
            &fast,
            &engine.transmitting,
            &fast_progress,
        );
        fill_output(
            &mut vec![0.0; 2_200],
            1,
            1_000,
            &slow,
            &engine.transmitting,
            &slow_progress,
        );
        engine.finish_if_complete();
        assert!(engine.is_transmitting());
        assert_eq!(engine.completed_buttons(), 0);
        assert_eq!(engine.phase_label(), "ENVIANDO TONOS");
        fill_output(
            &mut vec![0.0; 301],
            1,
            1_000,
            &slow,
            &engine.transmitting,
            &slow_progress,
        );
        assert_eq!(engine.completed_buttons(), 1);
        engine.finish_if_complete();
        assert!(!engine.is_transmitting());
    }

    #[test]
    fn tones_continue_into_voice_without_releasing_transmission() {
        let state = state(
            vec![Segment {
                frequency: 600.9,
                samples: 2,
                audio: None,
                completes_button: true,
            }],
            true,
        );
        let progress = progress();
        let transmitting = Arc::new(AtomicBool::new(true));
        state.lock().mic_queue.lock().push_back(0.9);
        fill_output(&mut [0.0; 3], 1, 1_000, &state, &transmitting, &progress);
        assert!(transmitting.load(Ordering::Relaxed));
        assert_eq!(progress.phase.load(Ordering::Relaxed), PHASE_MICROPHONE);
        assert_eq!(progress.completed_buttons.load(Ordering::Relaxed), 1);
        assert!(state.lock().mic_queue.lock().is_empty());
        state.lock().mic_queue.lock().push_back(0.25);
        let mut sample = [0.0];
        fill_output(&mut sample, 1, 1_000, &state, &transmitting, &progress);
        assert_eq!(sample[0], 0.25);
    }

    #[test]
    fn shared_microphone_fans_out_mono_samples_at_each_output_rate() {
        let slow = Arc::new(Mutex::new(VecDeque::new()));
        let fast = Arc::new(Mutex::new(VecDeque::new()));
        let fanout = Arc::new(Mutex::new(MicFanout {
            input_rate: 4,
            input_channels: 2,
            targets: vec![
                MicTarget {
                    output_rate: 2,
                    accumulator: 0,
                    queue: Arc::clone(&slow),
                },
                MicTarget {
                    output_rate: 8,
                    accumulator: 0,
                    queue: Arc::clone(&fast),
                },
            ],
        }));
        push_microphone(&[1.0, 3.0, 3.0, 5.0], &fanout);
        assert_eq!(slow.lock().iter().copied().collect::<Vec<_>>(), vec![4.0]);
        assert_eq!(
            fast.lock().iter().copied().collect::<Vec<_>>(),
            vec![2.0, 2.0, 4.0, 4.0]
        );
    }

    type PttEvents = Arc<Mutex<Vec<(String, &'static str, bool)>>>;

    #[test]
    fn zello_cannot_extend_radio_carrier_or_abort_a_working_radio() {
        for voice in [false, true] {
            let mut engine = AudioEngine::new();
            let events: PttEvents = Arc::default();
            engine.serial = key_ports(&["COM4".into(), "COM5".into()], |name| {
                Ok(Box::new(MockPtt {
                    name: name.into(),
                    events: events.clone(),
                    fail_activation: false,
                }))
            })
            .unwrap();
            engine.open_microphone = voice;
            engine.has_radio = true;
            engine.transmitting.store(true, Ordering::Relaxed);
            engine.progress = vec![Arc::default(), Arc::default()];
            let state = if voice {
                TxState::Failed("Desconectado".into())
            } else {
                TxState::Pending
            };
            engine.digital.push(DigitalOutput {
                id: Uuid::new_v4(),
                name: "Móviles".into(),
                tx: zello::Transmission::simulated(state),
                progress: progress(),
            });
            engine.finish_if_complete();
            assert!(engine.is_transmitting());
            assert_eq!(engine.serial.len(), if voice { 2 } else { 0 });
            assert_eq!(engine.zello_warning().is_some(), voice);
            engine.stop();
            if !voice {
                assert!(
                    engine
                        .zello_warning()
                        .unwrap()
                        .contains("antes de que Zello")
                );
            }
            assert_eq!(
                events
                    .lock()
                    .iter()
                    .filter(|e| e.1 == "RTS" && !e.2)
                    .count(),
                2
            );
            assert!(!engine.needs_polling());
        }
    }

    #[test]
    fn losing_the_only_digital_destination_stops_voice_even_with_monitor() {
        let mut engine = AudioEngine::new();
        engine.open_microphone = true;
        engine.transmitting.store(true, Ordering::Relaxed);
        engine.progress.push(progress());
        engine.progress[0]
            .completed_buttons
            .store(1, Ordering::Relaxed);
        engine.digital.push(DigitalOutput {
            id: Uuid::new_v4(),
            name: "Móviles".into(),
            tx: zello::Transmission::simulated(TxState::Failed("Interrumpido".into())),
            progress: progress(),
        });
        assert_eq!(engine.completed_buttons(), 0);
        engine.finish_if_complete();
        assert!(!engine.is_transmitting());
        assert!(engine.take_error().is_some());
        assert!(engine.zello_warning().unwrap().contains("Interrumpido"));
    }

    struct MockPtt {
        name: String,
        events: PttEvents,
        fail_activation: bool,
    }
    impl PttControl for MockPtt {
        fn set_dtr(&mut self, active: bool) -> Result<()> {
            self.events.lock().push((self.name.clone(), "DTR", active));
            Ok(())
        }
        fn set_rts(&mut self, active: bool) -> Result<()> {
            self.events.lock().push((self.name.clone(), "RTS", active));
            if active && self.fail_activation {
                return Err(anyhow!("Fallo controlado"));
            }
            Ok(())
        }
    }

    #[test]
    fn opening_later_port_failure_releases_every_previously_keyed_port() {
        let events: PttEvents = Arc::new(Mutex::new(Vec::new()));
        let result = key_ports(&["COM4".into(), "COM5".into(), "COM6".into()], |name| {
            if name == "COM6" {
                return Err(anyhow!("Puerto ocupado"));
            }
            Ok(Box::new(MockPtt {
                name: name.into(),
                events: Arc::clone(&events),
                fail_activation: false,
            }))
        });
        assert!(result.is_err());
        for name in ["COM4", "COM5"] {
            let events = events.lock();
            assert!(events.contains(&(name.into(), "RTS", true)));
            assert!(events.contains(&(name.into(), "RTS", false)));
            assert!(events.contains(&(name.into(), "DTR", false)));
        }
    }

    #[test]
    fn activation_failure_releases_failing_port_and_previously_keyed_ports() {
        let events: PttEvents = Arc::new(Mutex::new(Vec::new()));
        let result = key_ports(&["COM4".into(), "COM5".into()], |name| {
            Ok(Box::new(MockPtt {
                name: name.into(),
                events: Arc::clone(&events),
                fail_activation: name == "COM5",
            }))
        });
        assert!(result.is_err());
        for name in ["COM4", "COM5"] {
            let port_events: Vec<_> = events
                .lock()
                .iter()
                .filter(|e| e.0 == name)
                .cloned()
                .collect();
            assert_eq!(
                port_events.iter().map(|e| (e.1, e.2)).collect::<Vec<_>>(),
                vec![
                    ("DTR", false),
                    ("RTS", true),
                    ("RTS", false),
                    ("DTR", false)
                ]
            );
        }
    }

    #[test]
    fn successful_multi_ptt_retains_ownership_until_explicit_stop() {
        let events: PttEvents = Arc::new(Mutex::new(Vec::new()));
        let ports = key_ports(&["COM4".into(), "COM5".into()], |name| {
            Ok(Box::new(MockPtt {
                name: name.into(),
                events: Arc::clone(&events),
                fail_activation: false,
            }))
        })
        .unwrap();
        assert_eq!(events.lock().len(), 4);
        assert!(!events.lock().iter().any(|e| e.1 == "RTS" && !e.2));
        drop(ports);
        assert_eq!(events.lock().len(), 8);
    }

    #[test]
    fn asynchronous_audio_failure_stops_all_ports_in_voice_and_button_modes() {
        for open_microphone in [true, false] {
            let events: PttEvents = Arc::new(Mutex::new(Vec::new()));
            let mut engine = AudioEngine::new();
            engine.open_microphone = open_microphone;
            engine.serial = key_ports(&["COM4".into(), "COM5".into()], |name| {
                Ok(Box::new(MockPtt {
                    name: name.into(),
                    events: Arc::clone(&events),
                    fail_activation: false,
                }))
            })
            .unwrap();
            engine.transmitting.store(true, Ordering::Relaxed);
            assert!(engine.needs_polling());
            record_stream_error(
                &engine.error,
                &engine.transmitting,
                "USB desconectada".into(),
            );
            assert!(!engine.is_transmitting());
            assert!(engine.needs_polling());
            engine.finish_if_complete();
            assert!(engine.serial.is_empty());
            assert!(!engine.needs_polling());
            assert_eq!(
                events
                    .lock()
                    .iter()
                    .filter(|e| e.1 == "RTS" && !e.2)
                    .count(),
                2
            );
            assert_eq!(engine.take_error().as_deref(), Some("USB desconectada"));
            assert!(engine.take_error().is_none());
        }
    }

    #[test]
    fn a_fresh_start_clears_stale_asynchronous_errors_without_opening_hardware() {
        let mut engine = AudioEngine::new();
        record_stream_error(&engine.error, &engine.transmitting, "Error anterior".into());
        let result = engine.start_push_to_talk(TransmissionConfig {
            channels: vec![],
            monitor_device: None,
            demo_mode: true,
            prekey_ms: 300,
            tone_volume: 0.7,
            microphone_volume: 1.0,
        });
        assert!(result.is_err());
        assert!(engine.take_error().is_none());
    }

    #[test]
    fn error_arriving_between_finish_and_take_error_still_releases_every_port() {
        let events: PttEvents = Arc::new(Mutex::new(Vec::new()));
        let mut engine = AudioEngine::new();
        engine.open_microphone = true;
        engine.serial = key_ports(&["COM4".into(), "COM5".into()], |name| {
            Ok(Box::new(MockPtt {
                name: name.into(),
                events: Arc::clone(&events),
                fail_activation: false,
            }))
        })
        .unwrap();
        engine.transmitting.store(true, Ordering::Relaxed);
        engine.finish_if_complete();
        assert!(engine.needs_polling());
        record_stream_error(
            &engine.error,
            &engine.transmitting,
            "Error entre cuadros".into(),
        );
        assert_eq!(engine.take_error().as_deref(), Some("Error entre cuadros"));
        assert!(!engine.needs_polling());
        assert_eq!(
            events
                .lock()
                .iter()
                .filter(|e| e.1 == "RTS" && !e.2)
                .count(),
            2
        );
    }
}
