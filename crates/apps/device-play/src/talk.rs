//! The app on a device, and the game's agent API in it, over the pairing.

use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::time::Duration;

use agent_proto::{Request, ServerLine};
use device_link::client::{Client, NoLink};
use device_link::pairing::Kept as Pairing;
use serde_json::Value;

/// How the app on one device is reached. Each connection is a new one.
#[derive(Clone, Debug)]
pub struct Way {
    pub at: Vec<SocketAddr>,
    pub pairing: Pairing,
}

impl Way {
    pub fn connect(&self) -> Result<Client, (NoLink, String)> {
        Client::connect(&self.at, &self.pairing)
    }

    /// One call of the game's agent API, on a connection of its own.
    pub fn call(&self, method: &str, params: Value, within: Duration) -> Result<Value, String> {
        let client = self.connect().map_err(|e| e.1)?;
        let mut game = Game::on(client, within)?;
        game.call(method, params)
    }

    /// A connection to the game that is kept: what one call claims, the next
    /// one uses.
    pub fn game(&self, within: Duration) -> Result<Game, String> {
        Game::on(self.connect().map_err(|e| e.1)?, within)
    }
}

/// The agent API of the game on a device.
pub struct Game {
    reads: std::io::BufReader<device_link::client::Reads>,
    writes: device_link::client::Writes,
    next: u64,
}

impl Game {
    fn on(client: Client, within: Duration) -> Result<Self, String> {
        client
            .set_timeout(Some(within))
            .map_err(|e| e.to_string())?;
        let (reads, writes, _) = client.agent().map_err(|e| format!("{e:#}"))?;
        Ok(Self {
            reads,
            writes,
            next: 0,
        })
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let request = Request {
            jsonrpc: "2.0".to_owned(),
            id: Some(self.next.into()),
            method: method.to_owned(),
            params,
            progress: false,
        };
        let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        line.push(b'\n');
        let io = |e: std::io::Error| format!("{method}: {e}");
        self.writes
            .write_all(&line)
            .and_then(|()| self.writes.flush())
            .map_err(io)?;
        loop {
            let mut line = String::new();
            if self.reads.read_line(&mut line).map_err(io)? == 0 {
                return Err(format!("{method}: the game ended the connection"));
            }
            // Its events are for those who subscribed.
            let Ok(ServerLine::Response(answer)) = serde_json::from_str(&line) else {
                continue;
            };
            if answer.id != Value::from(self.next) {
                continue;
            }
            return match answer.error {
                Some(error) => Err(error.message),
                None => Ok(answer.result.unwrap_or(Value::Null)),
            };
        }
    }
}
