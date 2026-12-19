use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use opus::{Application, Bitrate, Channels, Encoder};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};
use tokio_tungstenite::{
    WebSocketStream, connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use super::{
    Link, PERIOD, SharedLink, Start, TxState,
    protocol::{self, Event, FRAME, RATE},
};

#[cfg(test)]
mod tests;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const START_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
const IDLE_TIMEOUT: Duration = Duration::from_secs(65);

pub(super) struct Login {
    pub network: String,
    pub username: String,
    pub password: String,
    pub links: HashMap<String, SharedLink>,
}

impl Login {
    fn set_all(&self, state: Link) {
        for link in self.links.values() {
            *link.lock() = state.clone();
        }
    }
}

pub(super) fn run(
    login: Login,
    mut requests: mpsc::Receiver<Start>,
    closed: oneshot::Receiver<()>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        login.set_all(Link::Offline(
            "No se pudo iniciar la conexión de Zello".into(),
        ));
        return;
    };
    runtime.block_on(async {
        tokio::select! {
            biased;
            _ = closed => (),
            _ = reconnect(&login, &mut requests) => (),
        }
    });
    runtime.shutdown_background();
}

async fn reconnect(login: &Login, requests: &mut mpsc::Receiver<Start>) {
    let url = format!("wss://zellowork.io/ws/{}", login.network);
    let mut retry = 1;
    loop {
        let config = WebSocketConfig::default().max_message_size(Some(4 << 20));
        let started = Instant::now();
        let outcome = match timeout(
            CONNECT_TIMEOUT,
            connect_async_with_config(&url, Some(config), true),
        )
        .await
        {
            Ok(Ok((socket, _))) => serve(socket, login, requests).await,
            _ => Err(anyhow!("No se pudo conectar a Zello Work. Reintentando…")),
        };
        match outcome {
            // Credential rejection is final until the operator saves changes.
            Ok(()) => break,
            Err(err) => login.set_all(Link::Offline(err.to_string())),
        }
        // Never replay a previous dispatch when the network comes back.
        while let Ok(request) = requests.try_recv() {
            request.fail("Se perdió la conexión con Zello");
        }
        if started.elapsed() > IDLE_TIMEOUT {
            retry = 1;
        }
        sleep(Duration::from_secs(retry)).await;
        retry = (retry * 2).min(30);
        login.set_all(Link::Connecting);
    }
}

struct Outgoing {
    request: Start,
    deadline: Instant,
    id: Option<u32>,
    encoder: Encoder,
    pending: VecDeque<Vec<u8>>,
    end: bool,
}

impl Outgoing {
    fn new(request: Start) -> Result<Self> {
        let mut encoder = Encoder::new(RATE as u32, Channels::Mono, Application::Audio)?;
        encoder.set_bitrate(Bitrate::Bits(48_000))?;
        Ok(Self {
            request,
            deadline: Instant::now() + START_TIMEOUT,
            id: None,
            encoder,
            pending: VecDeque::new(),
            end: false,
        })
    }

    fn accept(&mut self, id: u32) {
        self.id = Some(id);
        let mut state = self.request.state.lock();
        if matches!(*state, TxState::Pending) {
            *state = TxState::Live;
        }
    }

    fn render(&mut self) -> Result<()> {
        if self.end {
            return Ok(());
        }
        let mut samples = [0.0; FRAME];
        self.end = (self.request.render)(&mut samples);
        for value in &mut samples {
            *value = value.clamp(-1.0, 1.0);
        }
        let encoded = self
            .encoder
            .encode_vec_float(&samples, 1275)
            .context("Error al codificar el audio de Zello")?;
        ensure!(
            self.pending.len() < 250,
            "Zello tardó demasiado en aceptar el audio"
        );
        self.pending.push_back(encoded);
        Ok(())
    }
}

async fn send<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    message: Message,
) -> Result<()> {
    timeout(WRITE_TIMEOUT, socket.send(message))
        .await
        .map_err(|_| anyhow!("Zello no respondió al envío"))?
        .map_err(|_| anyhow!("Se interrumpió el envío a Zello"))
}

async fn stop<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    seq: &mut u64,
    name: &str,
    id: u32,
) -> Result<()> {
    *seq += 1;
    send(socket, protocol::stop_stream(*seq, name, id).into()).await
}

// Keyed by the start command sequence, so a late reply cannot grant another PTT.
#[derive(Default)]
struct Streams {
    seq: u64,
    outgoing: HashMap<u64, Outgoing>,
    // A cancelled start has to be closed if and when the server grants it.
    cancelled: HashMap<u64, (String, Instant)>,
}

impl Streams {
    async fn begin<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        socket: &mut WebSocketStream<S>,
        request: Start,
    ) -> Result<()> {
        if request.cancelled() {
            return Ok(());
        }
        // Stop a previous press before requesting the next one on this channel.
        self.collect_stopped(socket).await?;
        if self
            .outgoing
            .values()
            .any(|s| s.request.name == request.name)
        {
            request.fail("Hay otra transmisión en este canal");
            return Ok(());
        }
        self.seq += 1;
        let stream = Outgoing::new(request)?;
        send(
            socket,
            protocol::start_stream(self.seq, &stream.request.name).into(),
        )
        .await?;
        self.outgoing.insert(self.seq, stream);
        Ok(())
    }

    async fn reply<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        socket: &mut WebSocketStream<S>,
        seq: u64,
        result: Result<Option<u32>, String>,
    ) -> Result<()> {
        if let Some((name, _)) = self.cancelled.remove(&seq) {
            if let Ok(Some(id)) = result {
                stop(socket, &mut self.seq, &name, id).await?;
            }
        } else if let Some(stream) = self.outgoing.get_mut(&seq) {
            if stream.id.is_some() {
                return Ok(());
            }
            match result {
                Ok(Some(id)) => {
                    if Instant::now() >= stream.deadline {
                        stream
                            .request
                            .fail("Zello no confirmó el inicio en 5 segundos");
                        let name = stream.request.name.clone();
                        self.outgoing.remove(&seq);
                        stop(socket, &mut self.seq, &name, id).await?;
                    } else {
                        stream.accept(id);
                    }
                }
                Ok(None) => bail!("Zello no confirmó el identificador de transmisión"),
                Err(reason) => {
                    stream.request.fail(reason);
                    self.outgoing.remove(&seq);
                }
            }
        }
        Ok(())
    }

    async fn collect_stopped<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        socket: &mut WebSocketStream<S>,
    ) -> Result<()> {
        let mut close = Vec::new();
        self.outgoing.retain(|&seq, stream| {
            if stream.id.is_none() && Instant::now() >= stream.deadline {
                stream
                    .request
                    .fail("Zello no confirmó el inicio en 5 segundos");
            }
            if !stream.request.cancelled()
                && !matches!(*stream.request.state.lock(), TxState::Failed(_))
            {
                return true;
            }
            let name = stream.request.name.clone();
            if let Some(id) = stream.id {
                close.push((name, id));
            } else {
                self.cancelled.insert(seq, (name, stream.deadline));
            }
            false
        });
        for (name, id) in close {
            stop(socket, &mut self.seq, &name, id).await?;
        }
        // Keep listening for late grants while a sibling channel is still live.
        // Reset the connection only when doing so cannot interrupt that dispatch.
        ensure!(
            !self.outgoing.is_empty()
                || !self
                    .cancelled
                    .values()
                    .any(|(_, deadline)| Instant::now() >= *deadline),
            "Zello no confirmó el cierre de la transmisión"
        );
        Ok(())
    }

    async fn tick<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        socket: &mut WebSocketStream<S>,
    ) -> Result<()> {
        self.collect_stopped(socket).await?;
        for stream in self.outgoing.values_mut() {
            if let Err(err) = stream.render() {
                stream.request.fail(err.to_string());
                continue;
            }
            let Some(id) = stream.id else { continue };
            while let Some(frame) = stream.pending.pop_front() {
                if stream.request.cancelled() {
                    break;
                }
                send(socket, protocol::packet(id, &frame).into()).await?;
            }
            if stream.end && !stream.request.cancelled() {
                stop(socket, &mut self.seq, &stream.request.name, id).await?;
                *stream.request.state.lock() = TxState::Finished;
            }
        }
        self.outgoing
            .retain(|_, s| !matches!(*s.request.state.lock(), TxState::Finished));
        Ok(())
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>,
    login: &Login,
    requests: &mut mpsc::Receiver<Start>,
) -> Result<()> {
    let connected_at = std::time::Instant::now();
    let names: Vec<_> = login.links.keys().cloned().collect();
    let mut streams = Streams {
        seq: 1,
        ..Default::default()
    };
    send(
        &mut socket,
        protocol::logon(1, &login.username, &login.password, &names).into(),
    )
    .await?;
    let mut logged_in = false;
    let mut joining = login.links.clone();
    let mut online: HashMap<String, SharedLink> = HashMap::new();
    let mut last_rx = Instant::now();
    let join_deadline = last_rx + CONNECT_TIMEOUT;
    let mut clock = interval(PERIOD);
    clock.set_missed_tick_behavior(MissedTickBehavior::Burst);
    loop {
        tokio::select! {
            _ = sleep_until(last_rx + IDLE_TIMEOUT) => bail!("Zello no responde. Reconectando…"),
            _ = sleep_until(join_deadline), if !logged_in || !joining.is_empty() => {
                ensure!(logged_in, "Zello no confirmó el acceso");
                for (_, link) in joining.drain() {
                    *link.lock() = Link::Offline("Zello no confirmó el canal. Revisa el nombre y los permisos".into());
                }
            }
            Some(request) = requests.recv() => {
                if logged_in && request.prepared >= connected_at && online.contains_key(&request.name.to_lowercase()) {
                    if streams.outgoing.is_empty() { clock.reset_after(PERIOD); }
                    streams.begin(&mut socket, request).await?;
                } else {
                    request.fail("Canal de Zello desconectado");
                }
            }
            due = clock.tick(), if !streams.outgoing.is_empty() || !streams.cancelled.is_empty() => {
                ensure!(due.elapsed() < WRITE_TIMEOUT, "Se perdió el ritmo de audio de Zello");
                streams.tick(&mut socket).await?;
            }
            incoming = socket.next() => {
                last_rx = Instant::now();
                let event = match incoming {
                    Some(Ok(Message::Text(text))) => protocol::parse(&text)?,
                    Some(Ok(Message::Ping(data))) => {
                        send(&mut socket, Message::Pong(data)).await?;
                        continue;
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => bail!("Se perdió la conexión con Zello"),
                    _ => continue, // This console only transmits. Ignore incoming media.
                };
                match event {
                    Event::Reply {seq: 1, result} if !logged_in => {
                        if let Err(error) = result {
                            login.set_all(Link::Offline(error));
                            return Ok(());
                        }
                        logged_in = true;
                        for link in online.values() {
                            *link.lock() = Link::Online;
                        }
                    }
                    Event::Reply {seq, result} => streams.reply(&mut socket, seq, result).await?,
                    Event::Channel {name, online: connected, error} => {
                        let key = name.to_lowercase();
                        let Some((name, link)) = login.links.iter().find(|(n,_)| n.to_lowercase() == key) else { continue };
                        joining.remove(name);
                        if connected {
                            online.insert(key, link.clone());
                            if logged_in { *link.lock() = Link::Online; }
                        } else {
                            online.remove(&key);
                            let reason = error.unwrap_or_else(|| "Canal de Zello desconectado".to_owned());
                            *link.lock() = Link::Offline(reason.clone());
                            for stream in streams.outgoing.values().filter(|s| s.request.name == *name) {
                                stream.request.fail(reason.clone());
                            }
                        }
                    }
                    Event::Stopped(id) => {
                        streams.outgoing.retain(|_, stream| {
                            if stream.id == Some(id) {
                                stream.request.fail("Zello interrumpió la transmisión");
                                false
                            } else { true }
                        });
                    }
                    Event::Disconnected => bail!("Zello cerró la sesión"),
                    Event::Other => (),
                }
            }
        }
    }
}
