//! Connections a host carries itself, with no listener here: the browser
//! game's, which the dev server relays from its sockets to the page
//! (docs/extensions/agent/agent-api.md, "The browser game"). Each is an
//! in-process connection ([`Agent::connect`]) under the host's own id.
//! Lines go in with [`Relay::line`]; answers and events come out of
//! [`Relay::take`], for the host to carry back.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use crate::{Agent, ConnId};

/// Lines a relayed connection may have waiting before the agent drops it
/// (the socket server's own bound).
const OUT_QUEUE: usize = 4096;

/// What [`Relay::take`] hands the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// A line (an answer or an event) for the host's connection `id`.
    Line(u32, String),
    /// The agent dropped connection `id` (it stopped reading, or it closed
    /// and everything it asked is answered): the host closes its end.
    Closed(u32),
}

struct Link {
    conn: ConnId,
    rx: Receiver<String>,
}

/// The host's connections, by its ids, over one [`Agent`].
pub struct Relay {
    agent: Agent,
    links: BTreeMap<u32, Link>,
}

impl Relay {
    pub fn new(agent: Agent) -> Relay {
        Relay { agent, links: BTreeMap::new() }
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    /// A new connection `id`. One already open under `id` is closed first.
    pub fn open(&mut self, id: u32) {
        self.close(id);
        let (tx, rx) = sync_channel(OUT_QUEUE);
        let conn = self.agent.connect(tx);
        self.links.insert(id, Link { conn, rx });
    }

    /// A line from connection `id` (opened first if it isn't). Parse
    /// errors and refusals are answered at once; the rest at the game's
    /// next boundary.
    pub fn line(&mut self, id: u32, line: &str) {
        if !self.links.contains_key(&id) {
            self.open(id);
        }
        let conn = self.links[&id].conn;
        self.agent.submit(conn, line);
    }

    /// Connection `id` closed on the host's side: a claim it held is
    /// released (a pause it left resumes) and nothing more goes to it.
    pub fn close(&mut self, id: u32) {
        if let Some(link) = self.links.remove(&id) {
            self.agent.disconnect(link.conn);
        }
    }

    /// Closes every connection (the page's link to the dev server went).
    pub fn close_all(&mut self) {
        let ids: Vec<u32> = self.links.keys().copied().collect();
        for id in ids {
            self.close(id);
        }
    }

    /// Every line waiting, in order per connection, then a [`Out::Closed`]
    /// for each connection the agent dropped.
    pub fn take(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for (&id, link) in &self.links {
            loop {
                match link.rx.try_recv() {
                    Ok(line) => out.push(Out::Line(id, line)),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        gone.push(id);
                        break;
                    }
                }
            }
        }
        for id in gone {
            self.links.remove(&id);
            out.push(Out::Closed(id));
        }
        out
    }

    /// How many connections are open.
    pub fn len(&self) -> usize {
        self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use agent_proto::{Request, code, method};
    use serde_json::{Value, json};

    use super::*;
    use crate::reader::GameStatus;

    /// No game: the status is empty.
    struct NoGuest;
    impl crate::Reader for NoGuest {
        fn status(&mut self) -> GameStatus {
            GameStatus::default()
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(Vec::new())
        }
    }

    fn ask(r: &mut Relay, id: u32, rpc: u64, m: &str, params: Value) {
        r.line(id, &serde_json::to_string(&Request::new(rpc, m, params)).unwrap());
    }

    fn lines(out: &[Out], id: u32) -> Vec<Value> {
        out.iter()
            .filter_map(|o| match o {
                Out::Line(i, l) if *i == id => Some(serde_json::from_str(l).unwrap()),
                _ => None,
            })
            .collect()
    }

    /// Two relayed connections each get their own answers, at the
    /// boundary the game reaches.
    #[test]
    fn each_connection_gets_its_own_answers() {
        let mut r = Relay::new(Agent::new());
        ask(&mut r, 7, 1, method::STATUS, Value::Null);
        ask(&mut r, 9, 2, method::METHODS, Value::Null);
        ask(&mut r, 9, 3, "no.such.method", Value::Null);
        assert!(r.take().is_empty(), "answered at a boundary, not at once");
        r.agent().between_slices(&mut NoGuest, 3);
        let out = r.take();
        let seven = lines(&out, 7);
        let nine = lines(&out, 9);
        assert_eq!(seven.len(), 1);
        assert_eq!(seven[0]["id"], 1);
        assert_eq!(seven[0]["result"]["at"]["present"], 3);
        assert_eq!(nine.len(), 2);
        assert_eq!(nine[0]["id"], 2);
        assert!(nine[0]["result"].as_array().unwrap().iter().any(|m| m == method::STATUS));
        assert_eq!(nine[1]["error"]["code"], code::METHOD_NOT_FOUND);
    }

    /// A line that isn't JSON is answered at once, as on a socket.
    #[test]
    fn a_bad_line_is_answered_at_once() {
        let mut r = Relay::new(Agent::new());
        r.line(1, "{not json");
        let out = lines(&r.take(), 1);
        assert_eq!(out[0]["error"]["code"], code::PARSE);
    }

    /// A gated method is refused at once with the gate's reason and left
    /// out of `session.methods`; a notification of one gets no answer.
    #[test]
    fn the_gate_refuses_and_hides_methods() {
        let a = Agent::new();
        a.set_gate(|m| {
            if m == method::PAUSE || m == method::STEP {
                Err(format!("{m} is not available here"))
            } else {
                Ok(())
            }
        });
        let mut r = Relay::new(a);
        ask(&mut r, 1, 1, method::PAUSE, Value::Null);
        let out = lines(&r.take(), 1);
        assert_eq!(out[0]["error"]["code"], code::UNAVAILABLE);
        assert_eq!(out[0]["error"]["message"], "session.pause is not available here");
        r.line(1, &json!({"jsonrpc": "2.0", "method": method::STEP, "params": {"ticks": 1}}).to_string());
        ask(&mut r, 1, 2, method::METHODS, Value::Null);
        r.agent().between_slices(&mut NoGuest, 0);
        let out = lines(&r.take(), 1);
        assert_eq!(out.len(), 1, "the notification got nothing: {out:?}");
        let listed = out[0]["result"].as_array().unwrap();
        assert!(listed.iter().any(|m| m == method::STATUS));
        assert!(!listed.iter().any(|m| m == method::PAUSE || m == method::STEP));
    }

    /// Closing a connection releases its claim; a connection the agent
    /// drops comes out as closed once its lines are taken.
    #[test]
    fn closing_releases_the_claim_and_drops_the_link() {
        let mut r = Relay::new(Agent::new());
        ask(&mut r, 1, 1, method::CLAIM, Value::Null);
        r.agent().between_slices(&mut NoGuest, 0);
        assert_eq!(lines(&r.take(), 1)[0]["result"]["controller"], true);
        r.close(1);
        assert!(r.is_empty());
        ask(&mut r, 2, 1, method::STATUS, Value::Null);
        r.agent().between_slices(&mut NoGuest, 0);
        let out = lines(&r.take(), 2);
        assert_eq!(out[0]["result"]["claimed"], false, "the closed connection's claim went with it");
        r.close_all();
        assert!(r.is_empty());
    }

    /// The agent's own status stamp, through a relayed connection, reads
    /// the game the reader gives.
    #[test]
    fn answers_read_the_game_at_the_boundary() {
        struct Game;
        impl crate::Reader for Game {
            fn status(&mut self) -> GameStatus {
                GameStatus { tick: Some(42), map: Some("ascension".into()), mode: Some("multiplayer".into()), bsp: Some(0) }
            }
            fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
                Ok(Vec::new())
            }
        }
        let mut r = Relay::new(Agent::new());
        ask(&mut r, 3, 1, method::STATUS, Value::Null);
        r.agent().between_slices(&mut Game, 5);
        let out = lines(&r.take(), 3);
        assert_eq!(out[0]["result"]["at"]["map"], "ascension");
        assert_eq!(out[0]["result"]["at"]["tick"], 42);
    }
}
