//! The game behind a Director observation: a socket, a lab relay Studio
//! registers ([`set_lab_opener`]), or an in-process transport the game
//! itself supplies ([`Game::Local`], [`LineRpc`]).
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint, RpcError};
use serde_json::{Value, json};

pub use studio_director::director::obs::*;

/// One JSON-RPC connection to the game, however it is carried.
pub trait Rpc: Send {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError>;
    /// How long one call may wait for its answer (`None`: forever).
    fn set_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()>;
    /// Breaks this connection's I/O from another thread.
    fn shutdown_handle(&self) -> std::io::Result<Shutdown>;
}

impl Rpc for Client {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        Client::call(self, method, params)
    }

    fn set_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        Client::set_timeout(self, timeout)
    }

    fn shutdown_handle(&self) -> std::io::Result<Shutdown> {
        let handle = Client::shutdown_handle(self)?;
        Ok(Shutdown::new(move || {
            let _ = handle.shutdown();
        }))
    }
}

/// Ends a connection's local I/O. It cannot revoke a call already sent.
pub struct Shutdown(Box<dyn Fn() + Send + Sync>);

impl Shutdown {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Box::new(f))
    }

    pub fn shutdown(&self) {
        (self.0)()
    }
}

/// Opens one in-process connection to the game.
pub type LocalOpen = dyn Fn() -> std::io::Result<Box<dyn Rpc>> + Send + Sync;

/// Where the Director reaches its game. A run may open more than one
/// connection (the grove and the arrival supply have their own).
#[derive(Clone)]
pub enum Game {
    Socket(Endpoint),
    /// The game process's own agent, without a socket.
    Local(Arc<LocalOpen>),
}

impl From<Endpoint> for Game {
    fn from(endpoint: Endpoint) -> Self {
        Self::Socket(endpoint)
    }
}

impl From<&Endpoint> for Game {
    fn from(endpoint: &Endpoint) -> Self {
        Self::Socket(endpoint.clone())
    }
}

impl From<&Game> for Game {
    fn from(game: &Game) -> Self {
        game.clone()
    }
}

impl std::fmt::Display for Game {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Socket(endpoint) => write!(f, "{endpoint}"),
            Self::Local(_) => f.write_str("the game's own agent"),
        }
    }
}

impl std::fmt::Debug for Game {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Game({self})")
    }
}

impl Game {
    /// A fresh connection with no read timeout set. A lab endpoint needs
    /// [`ClientLink`] and its relay.
    pub fn connect(&self) -> std::io::Result<Box<dyn Rpc>> {
        match self {
            Self::Local(open) => open(),
            Self::Socket(endpoint) => Ok(Box::new(Client::connect_to(endpoint)?)),
        }
    }

    fn open(&self) -> Result<Box<dyn Rpc>, String> {
        self.connect().map_err(|e| format!("connecting to {self}: {e}"))
    }
}

/// Opens a lab game's connection through its relay; the second value is
/// held as long as the connection is.
pub type LabOpener = fn(&Endpoint, Duration) -> Result<(Client, Box<dyn Any + Send>), String>;

static LAB: OnceLock<LabOpener> = OnceLock::new();

/// Studio's lab relay (`play::link::lab_client`). Without it a lab
/// endpoint is refused.
pub fn set_lab_opener(open: LabOpener) {
    let _ = LAB.set(open);
}

/// [`GameLink`] over one [`Rpc`] connection; lists `session.methods` on
/// connect.
pub struct ClientLink {
    rpc: Box<dyn Rpc>,
    methods: Vec<String>,
    // A timed-out line may already be partly consumed. Incursion must
    // never issue another write or reconcile a receipt on that stream.
    incursion_timeout: Option<Duration>,
    timed_out: bool,
    /// The relay child of a lab game's connection, held while the link is.
    _relay: Option<Box<dyn Any + Send>>,
}

impl ClientLink {
    pub fn connect(endpoint: &Endpoint) -> Result<ClientLink, String> {
        let mut link = Self::open(&endpoint.into(), None)?;
        link.discover()?;
        Ok(link)
    }

    pub fn incursion(
        game: impl Into<Game>,
        timeout: Duration,
    ) -> Result<(ClientLink, Shutdown), String> {
        let link = Self::open(&game.into(), Some(timeout))?;
        let shutdown = link.rpc.shutdown_handle().map_err(|e| e.to_string())?;
        Ok((link, shutdown))
    }

    fn open(game: &Game, incursion_timeout: Option<Duration>) -> Result<Self, String> {
        let (mut rpc, relay): (Box<dyn Rpc>, _) = match game {
            Game::Socket(endpoint @ Endpoint::Lab { .. }) => {
                let open = LAB
                    .get()
                    .ok_or_else(|| format!("{endpoint}: lab games are reached through Studio's relay"))?;
                let (client, relay) = open(endpoint, Duration::from_secs(10))?;
                (Box::new(client), Some(relay))
            }
            Game::Socket(endpoint) => (Box::new(Self::direct(endpoint)?), None),
            Game::Local(_) => {
                let mut rpc = game.open()?;
                rpc.set_timeout(Some(Duration::from_secs(10)))
                    .map_err(|e| format!("{game}: {e}"))?;
                (rpc, None)
            }
        };
        if let Some(timeout) = incursion_timeout {
            rpc.set_timeout(Some(timeout))
                .map_err(|e| format!("{game}: {e}"))?;
        }
        Ok(ClientLink {
            rpc,
            methods: Vec::new(),
            incursion_timeout,
            timed_out: false,
            _relay: relay,
        })
    }

    pub fn discover(&mut self) -> Result<(), String> {
        let methods = self.call(agent_proto::method::METHODS, Value::Null)?;
        self.methods = serde_json::from_value(methods).map_err(|_| {
            "session.methods answered something other than a list of names".to_owned()
        })?;
        Ok(())
    }

    fn direct(endpoint: &Endpoint) -> Result<Client, String> {
        let client = Client::connect_with_timeout(endpoint, Some(Duration::from_secs(5)))
            .map_err(|e| format!("connecting to the paired game at {endpoint}: {e}"))?;
        client
            .set_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| format!("{endpoint}: {e}"))?;
        Ok(client)
    }
}

impl GameLink for ClientLink {
    fn has(&self, method: &str) -> bool {
        self.methods.iter().any(|m| m == method)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.timed_out {
            return Err(format!(
                "{method}: Incursion connection expired after a timeout"
            ));
        }
        self.rpc.call(method, params).map_err(|e| match e {
            CallError::Rpc(e) => format!("{method}: {}", e.message),
            e if e.is_timeout() && self.incursion_timeout.is_some() => {
                self.timed_out = true;
                let timeout = self.incursion_timeout.unwrap();
                format!("{method}: Incursion socket timed out ({timeout:?} limit): {e}")
            }
            e => format!("{method}: {e}"),
        })
    }
}

/// An in-process connection over JSON-RPC lines: `submit` hands one
/// request line to the game (the agent's own queue, answered at its tick
/// boundaries like a socket's), and answers and events come back on `rx`.
pub struct LineRpc {
    submit: Box<dyn Fn(&str) + Send>,
    rx: Receiver<String>,
    close: Option<Box<dyn FnOnce() + Send>>,
    next: u64,
    timeout: Option<Duration>,
    closed: Arc<AtomicBool>,
}

/// What a closed connection says, as the socket client's does.
const CLOSED: &str = "the game closed the connection";

impl LineRpc {
    pub fn new(
        submit: impl Fn(&str) + Send + 'static,
        rx: Receiver<String>,
        close: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self {
            submit: Box::new(submit),
            rx,
            close: Some(Box::new(close)),
            next: 0,
            timeout: None,
            closed: Arc::default(),
        }
    }

    fn closed() -> CallError {
        CallError::Io(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, CLOSED))
    }
}

impl Rpc for LineRpc {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Self::closed());
        }
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        (self.submit)(&line.to_string());
        let deadline = self.timeout.map(|t| Instant::now() + t);
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Err(Self::closed());
            }
            let wait = deadline.map_or(Duration::from_millis(50), |end| {
                end.saturating_duration_since(Instant::now()).min(Duration::from_millis(50))
            });
            let line = match self.rx.recv_timeout(wait) {
                Ok(line) => line,
                Err(RecvTimeoutError::Disconnected) => return Err(Self::closed()),
                Err(RecvTimeoutError::Timeout) => {
                    if deadline.is_some_and(|end| Instant::now() >= end) {
                        return Err(CallError::Io(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            format!("no answer to {method} in time"),
                        )));
                    }
                    continue;
                }
            };
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                return Err(CallError::Protocol(format!("not JSON: {line}")));
            };
            // Events and late answers to an earlier call are skipped.
            if reply.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                let error = serde_json::from_value::<RpcError>(error.clone())
                    .map_err(|e| CallError::Protocol(e.to_string()))?;
                return Err(CallError::Rpc(error));
            }
            return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn set_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.timeout = timeout;
        Ok(())
    }

    fn shutdown_handle(&self) -> std::io::Result<Shutdown> {
        let closed = self.closed.clone();
        Ok(Shutdown::new(move || closed.store(true, Ordering::SeqCst)))
    }
}

impl Drop for LineRpc {
    fn drop(&mut self) {
        if let Some(close) = self.close.take() {
            close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn line_calls_match_their_id_and_skip_events_and_late_answers() {
        let (tx, rx) = sync_channel(16);
        let closed = Arc::new(AtomicBool::new(false));
        let gone = closed.clone();
        let mut rpc = LineRpc::new(
            move |line: &str| {
                let request: Value = serde_json::from_str(line).unwrap();
                let id = request["id"].as_u64().unwrap();
                tx.send(json!({"jsonrpc":"2.0","id":id - 1,"result":"late"}).to_string()).unwrap();
                tx.send(json!({"jsonrpc":"2.0","method":"event","params":{}}).to_string()).unwrap();
                let reply = if request["method"] == "fail" {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":agent_proto::code::LOADING,"message":"loading"}})
                } else {
                    json!({"jsonrpc":"2.0","id":id,"result":request["params"]})
                };
                tx.send(reply.to_string()).unwrap();
            },
            rx,
            move || gone.store(true, Ordering::SeqCst),
        );
        assert_eq!(rpc.call("echo", json!({"a":1})).unwrap(), json!({"a":1}));
        let Err(CallError::Rpc(error)) = rpc.call("fail", Value::Null) else { panic!() };
        assert_eq!(error.code, agent_proto::code::LOADING);
        let stop = rpc.shutdown_handle().unwrap();
        stop.shutdown();
        assert_eq!(rpc.call("echo", Value::Null).unwrap_err().to_string(), CLOSED);
        drop(rpc);
        assert!(closed.load(Ordering::SeqCst));
    }

    #[test]
    fn an_unanswered_line_call_times_out() {
        let (_tx, rx) = sync_channel::<String>(1);
        let mut rpc = LineRpc::new(|_: &str| {}, rx, || {});
        rpc.set_timeout(Some(Duration::from_millis(20))).unwrap();
        assert!(rpc.call("x", Value::Null).unwrap_err().is_timeout());
    }

    #[test]
    fn a_lab_endpoint_needs_the_registered_relay() {
        let lab = Endpoint::Lab { host: "lab-mac".into(), target: "1".into(), pid: None, act: false };
        if LAB.get().is_none() {
            assert!(ClientLink::connect(&lab).err().unwrap().contains("relay"));
        }
    }
}
