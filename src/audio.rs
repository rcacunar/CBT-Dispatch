use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use parking_lot::Mutex;
use serialport::SerialPort;

use crate::{
    model::{ButtonMode, DispatchButton},
    storage,
};

const PHASE_IDLE: u8 = 0;
const PHASE_TONES: u8 = 1;
const PHASE_MICROPHONE: u8 = 2;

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

pub struct TransmissionConfig<'a> {
    pub output_device: Option<&'a str>,
    pub monitor_device: Option<&'a str>,
    pub input_device: Option<&'a str>,
    pub ptt_port: Option<&'a str>,
    pub prekey_ms: u32,
    pub tone_volume: f32,
    pub microphone_volume: f32,
}

pub struct AudioEngine {
    output_streams: Vec<Stream>,
    input_stream: Option<Stream>,
    serial: Option<Box<dyn SerialPort>>,
    transmitting: Arc<AtomicBool>,
    phase: Arc<AtomicU8>,
    completed_buttons: Arc<AtomicUsize>,
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            output_streams: vec![],
            input_stream: None,
            serial: None,
            transmitting: Arc::new(AtomicBool::new(false)),
            phase: Arc::new(AtomicU8::new(PHASE_IDLE)),
            completed_buttons: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn output_devices() -> Vec<String> {
        device_names(false)
    }
    pub fn input_devices() -> Vec<String> {
        device_names(true)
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
    pub fn completed_buttons(&self) -> usize {
        self.completed_buttons.load(Ordering::Relaxed)
    }
    pub fn phase_label(&self) -> &'static str {
        match self.phase.load(Ordering::Relaxed) {
            PHASE_TONES => "ENVIANDO TONOS",
            PHASE_MICROPHONE => "MICRÓFONO ABIERTO",
            _ => "LISTO",
        }
    }

    pub fn stop(&mut self) {
        self.input_stream = None;
        self.output_streams.clear();
        if let Some(port) = self.serial.as_mut() {
            let _ = port.write_request_to_send(false);
            let _ = port.write_data_terminal_ready(false);
        }
        self.serial = None;
        self.phase.store(PHASE_IDLE, Ordering::Relaxed);
        self.transmitting.store(false, Ordering::Relaxed);
    }

    pub fn start_transmission(
        &mut self,
        selected: &[DispatchButton],
        settings: TransmissionConfig<'_>,
    ) -> Result<()> {
        self.stop();
        self.completed_buttons.store(0, Ordering::Relaxed);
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
        settings: TransmissionConfig<'_>,
        activate_ptt: bool,
    ) -> Result<()> {
        self.stop();
        self.completed_buttons.store(0, Ordering::Relaxed);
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
        if !self.transmitting.load(Ordering::Relaxed) && !self.output_streams.is_empty() {
            self.stop();
        }
    }

    pub fn start_push_to_talk(&mut self, settings: TransmissionConfig<'_>) -> Result<()> {
        self.stop();
        self.completed_buttons.store(0, Ordering::Relaxed);
        let result = self.start_inner(&[], settings, true, true);
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn start_inner(
        &mut self,
        selected: &[DispatchButton],
        settings: TransmissionConfig<'_>,
        open_microphone: bool,
        use_ptt: bool,
    ) -> Result<()> {
        if use_ptt && let Some(name) = settings.ptt_port.filter(|n| !n.is_empty()) {
            let mut port = serialport::new(name, 9_600)
                .timeout(Duration::from_millis(250))
                .open()
                .with_context(|| format!("No se pudo abrir el puerto PTT {name}"))?;
            port.write_data_terminal_ready(false)?;
            port.write_request_to_send(true)
                .with_context(|| format!("No se pudo activar RTS en {name}"))?;
            self.serial = Some(port);
        }
        self.phase.store(PHASE_TONES, Ordering::Relaxed);
        self.transmitting.store(true, Ordering::Relaxed);

        let host = cpal::default_host();
        let primary = find_output(&host, settings.output_device)
            .context("No hay una salida principal disponible")?;
        let primary_name = device_name(&primary).unwrap_or_default();
        let mut devices = vec![primary];
        if let Some(name) = settings.monitor_device.filter(|n| !n.is_empty()) {
            if name != primary_name {
                devices.push(
                    find_named_output(&host, name)
                        .with_context(|| format!("No se encontró el monitor {name}"))?,
                );
            }
        }

        let mut targets = vec![];
        for (output_index, device) in devices.into_iter().enumerate() {
            let supported = device.default_output_config()?;
            let format = supported.sample_format();
            let config: StreamConfig = supported.config();
            let rate = config.sample_rate as usize;
            let queue = Arc::new(Mutex::new(VecDeque::with_capacity(rate)));
            let state = OutputState {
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
                mic_queue: Arc::clone(&queue),
                open_microphone,
            };
            self.output_streams.push(build_output(
                &device,
                config,
                format,
                rate,
                state,
                Arc::clone(&self.transmitting),
                Arc::clone(&self.phase),
                if output_index == 0 {
                    Some(Arc::clone(&self.completed_buttons))
                } else {
                    None
                },
            )?);
            targets.push(MicTarget {
                output_rate: rate,
                accumulator: 0,
                queue,
            });
        }

        if open_microphone {
            let input = find_input(&host, settings.input_device)
                .context("No hay un micrófono disponible")?;
            let supported = input.default_input_config()?;
            let format = supported.sample_format();
            let config: StreamConfig = supported.config();
            let fanout = MicFanout {
                input_rate: config.sample_rate as usize,
                input_channels: config.channels as usize,
                targets,
            };
            self.input_stream = Some(build_input(&input, config, format, fanout)?);
            self.input_stream.as_ref().unwrap().play()?;
        }
        for stream in &self.output_streams {
            stream.play()?;
        }
        Ok(())
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn device_name(device: &Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}
fn device_names(input: bool) -> Vec<String> {
    let host = cpal::default_host();
    let devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    };
    let mut names: Vec<_> = devices
        .map(|d| d.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}
fn find_named_output(host: &cpal::Host, name: &str) -> Option<Device> {
    host.output_devices()
        .ok()?
        .find(|d| device_name(d).as_deref() == Some(name))
}
fn find_output(host: &cpal::Host, name: Option<&str>) -> Option<Device> {
    name.and_then(|n| find_named_output(host, n))
        .or_else(|| host.default_output_device())
}
fn find_input(host: &cpal::Host, name: Option<&str>) -> Option<Device> {
    name.and_then(|name| {
        host.input_devices()
            .ok()?
            .find(|d| device_name(d).as_deref() == Some(name))
    })
    .or_else(|| host.default_input_device())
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
    phase: Arc<AtomicU8>,
    progress: Option<Arc<AtomicUsize>>,
) -> Result<Stream> {
    let channels = config.channels as usize;
    let state = Arc::new(Mutex::new(state));
    let err = |e| log::error!("Error en salida de audio: {e}");
    Ok(match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |d: &mut [f32], _| {
                fill_output(
                    d,
                    channels,
                    rate,
                    &state,
                    &transmitting,
                    &phase,
                    progress.as_ref(),
                )
            },
            err,
            None,
        )?,
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |d: &mut [i16], _| {
                let mut b = vec![0.0; d.len()];
                fill_output(
                    &mut b,
                    channels,
                    rate,
                    &state,
                    &transmitting,
                    &phase,
                    progress.as_ref(),
                );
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
                fill_output(
                    &mut b,
                    channels,
                    rate,
                    &state,
                    &transmitting,
                    &phase,
                    progress.as_ref(),
                );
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
    phase: &Arc<AtomicU8>,
    progress: Option<&Arc<AtomicUsize>>,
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
                if let Some(progress) = progress {
                    progress.store(s.completed_buttons, Ordering::Relaxed);
                }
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
                phase.store(PHASE_MICROPHONE, Ordering::Relaxed);
            }
            let mic = s.mic_queue.lock().pop_front().unwrap_or(0.0);
            mic * s.microphone_volume
        } else {
            phase.store(PHASE_IDLE, Ordering::Relaxed);
            transmitting.store(false, Ordering::Relaxed);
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
) -> Result<Stream> {
    let fanout = Arc::new(Mutex::new(fanout));
    let err = |e| log::error!("Error en micrófono: {e}");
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
