//! Socket readiness in the browser: there is none. The page has no sockets
//! to wait on (its transport is `live_net::page`, polled between steps), so
//! a readiness source never opens and the workers that need one (the QoS
//! responder) do not start. The API matches socket_wait.rs so its callers
//! compile unchanged (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::{
    io,
    net::{TcpStream, UdpSocket},
    sync::Arc,
    time::Duration,
};

fn unsupported<T>() -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, live_net::NOT_CONNECTED))
}

/// The readiness source the workers share: never made in the browser.
pub(crate) struct Poller {
    never: std::convert::Infallible,
}

impl Poller {
    pub(crate) fn new() -> io::Result<Self> {
        unsupported()
    }

    pub(crate) fn notify(&self) -> io::Result<()> {
        match self.never {}
    }
}

pub(crate) struct SocketWait {
    never: std::convert::Infallible,
}

impl SocketWait {
    pub(crate) fn new(poller: Arc<Poller>, _tcp: Option<&TcpStream>, _udp: Option<&UdpSocket>) -> io::Result<Self> {
        match poller.never {}
    }

    pub(crate) fn wait(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        match self.never {}
    }
}
