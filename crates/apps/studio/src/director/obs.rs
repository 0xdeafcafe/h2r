//! Studio owns the socket and the optional lab relay behind a Director observation.
use std::time::Duration;

use agent_proto::{CallError, Client, Endpoint};
use serde_json::Value;

pub use studio_director::director::obs::*;

/// [`GameLink`] over a live `agent_proto::Client`; lists `session.methods`
/// on connect.
pub struct ClientLink {
    client: Client,
    methods: Vec<String>,
    // A timed-out line may already be partly consumed. Incursion must
    // never issue another write or reconcile a receipt on that stream.
    incursion_timeout: Option<Duration>,
    timed_out: bool,
    /// The relay child of a lab game's connection, held while the link is.
    #[cfg(unix)]
    _relay: Option<crate::play::link::LabHold>,
}

impl ClientLink {
    pub fn connect(endpoint: &Endpoint) -> Result<ClientLink, String> {
        let mut link = Self::open(endpoint, None)?;
        link.discover()?;
        Ok(link)
    }

    pub(in crate::director) fn incursion(
        endpoint: &Endpoint,
        timeout: Duration,
    ) -> Result<(ClientLink, agent_proto::ConnectionShutdown), String> {
        let link = Self::open(endpoint, Some(timeout))?;
        let shutdown = link.client.shutdown_handle().map_err(|e| e.to_string())?;
        Ok((link, shutdown))
    }

    fn open(endpoint: &Endpoint, incursion_timeout: Option<Duration>) -> Result<Self, String> {
        // A lab game answers through the relay child (`play::link::lab_client`).
        #[cfg(unix)]
        let (client, relay) = if matches!(endpoint, Endpoint::Lab { .. }) {
            let (client, relay) = crate::play::link::lab_client(endpoint, Duration::from_secs(10))?;
            (client, Some(relay))
        } else {
            (Self::direct(endpoint)?, None)
        };
        #[cfg(not(unix))]
        let client = Self::direct(endpoint)?;
        if let Some(timeout) = incursion_timeout {
            client
                .set_timeout(Some(timeout))
                .map_err(|e| format!("{endpoint}: {e}"))?;
        }
        Ok(ClientLink {
            client,
            methods: Vec::new(),
            incursion_timeout,
            timed_out: false,
            #[cfg(unix)]
            _relay: relay,
        })
    }

    pub(in crate::director) fn discover(&mut self) -> Result<(), String> {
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
        self.client.call(method, params).map_err(|e| match e {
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
