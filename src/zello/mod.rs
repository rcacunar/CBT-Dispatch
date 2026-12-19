//! Outbound Zello Work channels. One persistent connection per network/account.
//! Neither the GUI nor the audio callbacks wait on a socket or an Opus encoder.
mod protocol;
mod session;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, ensure};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::model::{AppConfig, CommunicationChannel, ZelloConfig};

pub const RATE: usize = protocol::RATE;
const PERIOD: Duration = Duration::from_millis(20);

#[derive(Clone)]
enum Link {
    Demo,
    NoPassword,
    Connecting,
    Online,
    Offline(String),
}

impl Link {
    fn detail(&self) -> Option<String> {
        match self {
            Self::Offline(message) => Some(message.clone()),
            Self::NoPassword => {
                Some("Ingresa la contraseña de sesión en Configuración → Canales".into())
            }
            Self::Connecting => Some("Esperando conexión con Zello Work".into()),
            _ => None,
        }
    }
}

type SharedLink = Arc<Mutex<Link>>;

#[derive(Default)]
pub struct Zello {
    routes: HashMap<Uuid, Route>,
    // Dropping these interrupts even a login, backoff, or pending socket write.
    shutdown: Vec<oneshot::Sender<()>>,
}

struct Route {
    config: ZelloConfig,
    link: SharedLink,
    commands: Option<mpsc::Sender<Start>>,
}

impl Zello {
    pub fn configure(&mut self, config: &AppConfig, passwords: &HashMap<(String, String), String>) {
        self.shutdown.clear();
        self.routes.clear();
        let mut accounts = HashMap::<_, Vec<Uuid>>::new();
        for channel in &config.channels {
            let Some(z) = &channel.zello else { continue };
            let link = if config.demo_mode {
                Link::Demo
            } else if let Err(reason) = z.validate() {
                Link::Offline(reason)
            } else if passwords.get(&z.account()).is_some_and(|p| !p.is_empty()) {
                accounts.entry(z.account()).or_default().push(channel.id);
                Link::Connecting
            } else {
                Link::NoPassword
            };
            self.routes.insert(
                channel.id,
                Route {
                    config: z.clone(),
                    link: Arc::new(Mutex::new(link)),
                    commands: None,
                },
            );
        }
        for (account, ids) in accounts {
            let (commands, receiver) = mpsc::channel(128);
            let (shutdown, closed) = oneshot::channel();
            let mut links = HashMap::new();
            for id in &ids {
                let route = self.routes.get_mut(id).unwrap();
                route.commands = Some(commands.clone());
                links.insert(route.config.channel.clone(), route.link.clone());
            }
            let login = session::Login {
                network: account.0.clone(),
                username: self.routes[&ids[0]].config.username.clone(),
                password: passwords[&account].clone(),
                links,
            };
            match std::thread::Builder::new()
                .name("zello-work".into())
                .spawn(move || session::run(login, receiver, closed))
            {
                Ok(_) => self.shutdown.push(shutdown),
                Err(_) => {
                    for id in ids {
                        *self.routes[&id].link.lock() =
                            Link::Offline("No se pudo iniciar Zello".into());
                    }
                }
            }
        }
    }

    pub fn status(&self, id: Uuid) -> (String, bool) {
        let Some(route) = self.routes.get(&id) else {
            return ("Falta clave".into(), true);
        };
        let (text, error) = match &*route.link.lock() {
            Link::Demo => ("Demo", false),
            Link::NoPassword => ("Falta clave", true),
            Link::Connecting => ("Conectando", false),
            Link::Online => ("En línea", false),
            Link::Offline(_) => ("Sin conexión", true),
        };
        (text.into(), error)
    }

    pub fn detail(&self, id: Uuid) -> Option<String> {
        self.routes.get(&id)?.link.lock().detail()
    }

    pub fn prepare(&self, channel: &CommunicationChannel, demo: bool) -> Result<Target> {
        let z = channel
            .zello
            .as_ref()
            .ok_or_else(|| anyhow!("Falta el canal Zello"))?;
        let commands = if demo {
            None
        } else {
            let route = self
                .routes
                .get(&channel.id)
                .filter(|r| r.config == *z)
                .ok_or_else(|| anyhow!("Revisa la configuración de Zello"))?;
            let link = route.link.lock();
            ensure!(
                matches!(*link, Link::Online),
                "{}",
                link.detail().unwrap_or_else(|| "Zello desactivado".into())
            );
            Some(
                route
                    .commands
                    .clone()
                    .ok_or_else(|| anyhow!("Zello sin sesión"))?,
            )
        };
        Ok(Target {
            name: z.channel.clone(),
            commands,
            prepared: Instant::now(),
        })
    }
}

pub struct Target {
    name: String,
    commands: Option<mpsc::Sender<Start>>,
    prepared: Instant,
}

type Render = Box<dyn FnMut(&mut [f32]) -> bool + Send>;

struct Start {
    name: String,
    prepared: Instant,
    state: Arc<Mutex<TxState>>,
    render: Render,
}

#[derive(Clone)]
pub enum TxState {
    Pending,
    Live,
    Finished,
    Failed(String),
    Cancelled,
}

pub struct Transmission(Arc<Mutex<TxState>>);

impl Transmission {
    #[cfg(test)]
    pub fn simulated(state: TxState) -> Self {
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn state(&self) -> TxState {
        self.0.lock().clone()
    }

    /// Returns true if the operator released before the server granted PTT.
    pub fn cancel(&self) -> bool {
        let mut state = self.0.lock();
        let pending = matches!(*state, TxState::Pending);
        if matches!(*state, TxState::Pending | TxState::Live) {
            *state = TxState::Cancelled;
        }
        pending
    }
}

impl Drop for Transmission {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Start {
    fn fail(&self, error: impl Into<String>) {
        let mut state = self.state.lock();
        if matches!(*state, TxState::Live | TxState::Pending) {
            *state = TxState::Failed(error.into());
        }
    }

    fn cancelled(&self) -> bool {
        matches!(*self.state.lock(), TxState::Cancelled)
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        self.fail("Sesión de Zello interrumpida");
    }
}

impl Target {
    /// render returns true when the last frame of a buttons-only dispatch is ready.
    pub fn start(
        self,
        render: impl FnMut(&mut [f32]) -> bool + Send + 'static,
    ) -> Result<Transmission> {
        let tx = Transmission(Arc::new(Mutex::new(TxState::Pending)));
        let mut request = Start {
            name: self.name,
            prepared: self.prepared,
            state: tx.0.clone(),
            render: Box::new(render),
        };
        if let Some(commands) = self.commands {
            commands
                .try_send(request)
                .map_err(|_| anyhow!("Sesión de Zello no disponible"))?;
        } else {
            // Exercise the same audio clock in demo without a socket or a sound card.
            *tx.0.lock() = TxState::Live;
            std::thread::Builder::new()
                .name("zello-demo".into())
                .spawn(move || {
                    let mut next = std::time::Instant::now();
                    while !request.cancelled() {
                        next += PERIOD;
                        if (request.render)(&mut [0.0; protocol::FRAME]) {
                            *request.state.lock() = TxState::Finished;
                            break;
                        }
                        std::thread::sleep(
                            next.saturating_duration_since(std::time::Instant::now()),
                        );
                    }
                })?;
        }
        Ok(tx)
    }
}
