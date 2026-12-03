//! The one game session of a Studio instance (docs/apps/studio/game-view.md).
//!
//! Launching a game (`game.start`, F5) and connecting to one
//! (`game.connect`) are two ways to obtain the same [`Session`]. The
//! [`Resolver`] holds it: F5, the Game panel's picture, the pop-out, edits,
//! the camera, Stage, the mirror and `vr.*` all read the game they act on
//! from here, and nothing else holds a second game.
//!
//! * Process origin decides lifecycle rights ([`Origin`], [`Rights`]): only
//!   what Studio launched may be stopped or have its map replaced.
//! * A [`Session`] carries a nonce that names one process lifetime. A socket
//!   path or a PID alone can be reused; a reconnect to a different process
//!   is a new session, and a [`Stamp`] taken from the old one is refused
//!   ([`Resolver::admits`]), so queued writes never reach the new game.
//! * A batch playtest worker (`playtest.*`, `h2 sim batch`) is never
//!   selected: [`Resolver::mark_worker`] names it and [`Resolver::begin`]
//!   refuses it.
//!
//! The resolver is plain data. [`super::Play`] owns one and asks it before
//! it opens, replaces or ends a link.

use std::collections::HashSet;

use agent_proto::Endpoint;

/// Who started the process behind a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Studio started it (`h2 play --editor`).
    Launched,
    /// Someone else did; Studio connected to it.
    Connected,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Launched => "launched",
            Self::Connected => "connected",
        }
    }
}

/// What the origin lets Studio do to the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights {
    /// End the process.
    pub stop: bool,
    /// Replace its map (Stage, a different level).
    pub replace_map: bool,
    /// Edit from the first frame, without asking. A connected game opens
    /// read-only until the user enables editing once.
    pub edit_at_start: bool,
}

/// The game Studio acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub origin: Origin,
    pub endpoint: Endpoint,
    /// The process id, when known (`<pid>.sock`, or the child Studio holds).
    pub pid: Option<u32>,
    /// One per process lifetime in this Studio instance.
    pub nonce: u64,
}

impl Session {
    pub fn rights(&self) -> Rights {
        let own = self.origin == Origin::Launched;
        Rights {
            stop: own,
            replace_map: own,
            edit_at_start: own,
        }
    }
}

/// A write's claim on the session it was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub nonce: u64,
}

/// Why a session was not begun.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A batch playtest worker is never the interactive game.
    Worker,
    /// Another session is live; Studio holds one at a time.
    Busy { origin: Origin, endpoint: Endpoint },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Worker => {
                f.write_str("that process is a batch playtest worker, not a game to open")
            }
            Self::Busy {
                origin: Origin::Launched,
                endpoint,
            } => write!(
                f,
                "Studio's game at {endpoint} is running: stop it (game.stop) before connecting to another"
            ),
            Self::Busy {
                origin: Origin::Connected,
                endpoint,
            } => write!(
                f,
                "Studio is connected to the game at {endpoint}: disconnect it (game.disconnect) first"
            ),
        }
    }
}

/// How [`Resolver::begin`] took the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begun {
    /// A new lifetime: a new nonce.
    New,
    /// The same process again: the nonce stays.
    Same,
}

/// What F5 does, given the session and what is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayRoute {
    /// The session is connected: focus or resume it.
    Focus,
    /// The session is starting or reconnecting: the press is absorbed.
    Absorb,
    /// No session, and `n` games are running to use.
    Offer(usize),
    /// No session and none running: start this document's game.
    Start,
}

/// The state of the link, as far as the route cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Off,
    Starting,
    Reconnecting,
    Connected,
}

/// The one session, and the processes that can never be it.
#[derive(Debug, Default)]
pub struct Resolver {
    current: Option<Session>,
    next_nonce: u64,
    worker_pids: HashSet<u32>,
    worker_endpoints: Vec<Endpoint>,
}

impl Resolver {
    pub fn current(&self) -> Option<&Session> {
        self.current.as_ref()
    }

    /// Names a batch playtest worker's process, or its socket.
    pub fn mark_worker(&mut self, pid: Option<u32>, endpoint: Option<Endpoint>) {
        self.worker_pids.extend(pid);
        self.worker_endpoints.extend(endpoint);
    }

    pub fn is_worker(&self, endpoint: &Endpoint, pid: Option<u32>) -> bool {
        self.worker_endpoints.contains(endpoint)
            || pid.is_some_and(|p| self.worker_pids.contains(&p))
    }

    /// Whether `endpoint` could be begun now, without changing anything.
    pub fn check(
        &self,
        origin: Origin,
        endpoint: &Endpoint,
        pid: Option<u32>,
    ) -> Result<Begun, Refused> {
        if self.is_worker(endpoint, pid) {
            return Err(Refused::Worker);
        }
        let Some(live) = &self.current else {
            return Ok(Begun::New);
        };
        if &live.endpoint == endpoint {
            // The same socket: the same process unless a pid says otherwise.
            return Ok(match (live.pid, pid) {
                (Some(a), Some(b)) if a != b => Begun::New,
                _ => Begun::Same,
            });
        }
        match (live.origin, origin) {
            // Starting again replaces the game Studio started before.
            (Origin::Launched, Origin::Launched) => Ok(Begun::New),
            _ => Err(Refused::Busy {
                origin: live.origin,
                endpoint: live.endpoint.clone(),
            }),
        }
    }

    /// Takes `endpoint` as the session. Refused for a worker, and while
    /// another session is live (except a launch replacing a launch).
    pub fn begin(
        &mut self,
        origin: Origin,
        endpoint: Endpoint,
        pid: Option<u32>,
    ) -> Result<(Session, Begun), Refused> {
        let how = self.check(origin, &endpoint, pid)?;
        let nonce = match (how, &self.current) {
            (Begun::Same, Some(live)) => live.nonce,
            _ => {
                self.next_nonce += 1;
                self.next_nonce
            }
        };
        let pid = pid.or_else(|| {
            self.current
                .as_ref()
                .filter(|_| how == Begun::Same)
                .and_then(|s| s.pid)
        });
        let session = Session {
            origin,
            endpoint,
            pid,
            nonce,
        };
        self.current = Some(session.clone());
        Ok((session, how))
    }

    /// The link ended: no session.
    pub fn end(&mut self) {
        self.current = None;
    }

    /// A claim on the session as it is now.
    pub fn stamp(&self) -> Option<Stamp> {
        self.current.as_ref().map(|s| Stamp { nonce: s.nonce })
    }

    /// Whether a write stamped earlier still belongs to this session.
    pub fn admits(&self, stamp: Stamp) -> bool {
        self.current
            .as_ref()
            .is_some_and(|s| s.nonce == stamp.nonce)
    }

    /// A dropped link came back at the session's endpoint: whether the
    /// process answering is the one that was there. `None` for a pid that is
    /// not known on either side counts as the same.
    pub fn same_process(&self, pid: Option<u32>) -> bool {
        match (self.current.as_ref().and_then(|s| s.pid), pid) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }

    /// Whether Studio may end the process.
    pub fn may_stop(&self) -> Result<(), &'static str> {
        match &self.current {
            Some(s) if s.rights().stop => Ok(()),
            Some(_) => {
                Err("Studio did not start this game: disconnect from it instead of stopping it")
            }
            None => Err("there is no game session to stop"),
        }
    }

    /// Whether Studio may replace the map of the session's game.
    pub fn may_replace_map(&self) -> Result<(), &'static str> {
        match &self.current {
            Some(s) if s.rights().replace_map => Ok(()),
            Some(_) => Err(
                "this game was not started by Studio, so its map is not Studio's to replace: open its map in Studio, or stop being connected and start a managed game",
            ),
            None => Ok(()),
        }
    }

    /// Whether Studio may start a game of its own now: not while connected
    /// to one it did not start.
    pub fn may_launch(&self) -> Result<(), Refused> {
        match &self.current {
            Some(s) if s.origin == Origin::Connected => Err(Refused::Busy {
                origin: s.origin,
                endpoint: s.endpoint.clone(),
            }),
            _ => Ok(()),
        }
    }

    /// What F5 does now.
    pub fn play_route(&self, link: Link, running: usize) -> PlayRoute {
        match link {
            Link::Connected => PlayRoute::Focus,
            Link::Starting | Link::Reconnecting => PlayRoute::Absorb,
            Link::Off if running > 0 => PlayRoute::Offer(running),
            Link::Off => PlayRoute::Start,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn sock(name: &str) -> Endpoint {
        Endpoint::Unix(PathBuf::from(format!("/tmp/{name}.sock")))
    }

    #[test]
    fn launch_and_connect_give_the_same_kind_of_session() {
        let mut r = Resolver::default();
        let (launched, how) = r.begin(Origin::Launched, sock("a"), Some(10)).unwrap();
        assert_eq!(how, Begun::New);
        assert_eq!(r.current(), Some(&launched));
        r.end();
        let (connected, _) = r.begin(Origin::Connected, sock("b"), Some(11)).unwrap();
        assert_eq!(connected.origin, Origin::Connected);
        assert_ne!(
            launched.nonce, connected.nonce,
            "each lifetime has its own nonce"
        );
        assert_eq!(r.current().map(|s| &s.endpoint), Some(&sock("b")));
    }

    #[test]
    fn starting_again_replaces_the_launched_game_with_a_new_lifetime() {
        let mut r = Resolver::default();
        let (first, _) = r.begin(Origin::Launched, sock("a"), Some(10)).unwrap();
        let stamp = r.stamp().unwrap();
        let (second, how) = r.begin(Origin::Launched, sock("b"), Some(12)).unwrap();
        assert_eq!(how, Begun::New);
        assert_ne!(first.nonce, second.nonce);
        assert!(!r.admits(stamp), "a write for the replaced game is refused");
    }

    #[test]
    fn a_second_f5_while_starting_is_absorbed_and_a_connected_one_focuses() {
        let r = Resolver::default();
        assert_eq!(r.play_route(Link::Starting, 0), PlayRoute::Absorb);
        assert_eq!(
            r.play_route(Link::Starting, 3),
            PlayRoute::Absorb,
            "discovery never replaces a target"
        );
        assert_eq!(r.play_route(Link::Reconnecting, 1), PlayRoute::Absorb);
        assert_eq!(r.play_route(Link::Connected, 1), PlayRoute::Focus);
        assert_eq!(r.play_route(Link::Off, 2), PlayRoute::Offer(2));
        assert_eq!(r.play_route(Link::Off, 0), PlayRoute::Start);
    }

    #[test]
    fn a_live_connected_session_is_not_replaced_by_discovery_or_a_launch() {
        let mut r = Resolver::default();
        let (live, _) = r.begin(Origin::Connected, sock("ext"), Some(7)).unwrap();
        let busy = r
            .begin(Origin::Connected, sock("other"), Some(8))
            .unwrap_err();
        assert_eq!(
            busy,
            Refused::Busy {
                origin: Origin::Connected,
                endpoint: sock("ext")
            }
        );
        let busy = r
            .begin(Origin::Launched, sock("mine"), Some(9))
            .unwrap_err();
        assert!(matches!(busy, Refused::Busy { .. }));
        assert_eq!(r.current(), Some(&live), "the refusals changed nothing");
        assert!(busy.to_string().contains("game.disconnect"));
    }

    #[test]
    fn a_launched_session_is_not_replaced_by_connecting_elsewhere() {
        let mut r = Resolver::default();
        r.begin(Origin::Launched, sock("mine"), Some(9)).unwrap();
        let busy = r
            .begin(Origin::Connected, sock("ext"), Some(7))
            .unwrap_err();
        assert!(busy.to_string().contains("game.stop"), "{busy}");
    }

    #[test]
    fn reconnecting_to_the_same_process_keeps_the_nonce_and_a_new_one_does_not() {
        let mut r = Resolver::default();
        let (first, _) = r.begin(Origin::Connected, sock("a"), Some(10)).unwrap();
        let stamp = r.stamp().unwrap();
        let (again, how) = r.begin(Origin::Connected, sock("a"), Some(10)).unwrap();
        assert_eq!((how, again.nonce), (Begun::Same, first.nonce));
        assert!(r.admits(stamp));
        // The socket path was reused by another process.
        assert!(!r.same_process(Some(11)));
        let (reused, how) = r.begin(Origin::Connected, sock("a"), Some(11)).unwrap();
        assert_eq!(how, Begun::New);
        assert_ne!(reused.nonce, first.nonce);
        assert!(
            !r.admits(stamp),
            "a reconnect to another process cannot retarget pending writes"
        );
    }

    #[test]
    fn a_stamp_is_refused_once_the_session_ended() {
        let mut r = Resolver::default();
        r.begin(Origin::Connected, sock("a"), None).unwrap();
        let stamp = r.stamp().unwrap();
        r.end();
        assert!(!r.admits(stamp));
        r.begin(Origin::Connected, sock("a"), None).unwrap();
        assert!(!r.admits(stamp), "a fresh connect is a fresh lifetime");
        assert!(
            r.same_process(Some(3)),
            "an unknown pid on one side is not a mismatch"
        );
    }

    #[test]
    fn only_a_launched_game_may_be_stopped_or_have_its_map_replaced() {
        let mut r = Resolver::default();
        assert!(r.may_stop().is_err(), "no session, nothing to stop");
        assert!(
            r.may_replace_map().is_ok(),
            "no session: Stage starts its own"
        );
        r.begin(Origin::Connected, sock("ext"), Some(7)).unwrap();
        let why = r.may_stop().unwrap_err();
        assert!(why.contains("did not start"), "{why}");
        assert!(r.may_replace_map().is_err());
        let rights = r.current().unwrap().rights();
        assert!(!rights.stop && !rights.replace_map && !rights.edit_at_start);
        r.end();
        r.begin(Origin::Launched, sock("mine"), Some(9)).unwrap();
        assert!(r.may_stop().is_ok() && r.may_replace_map().is_ok());
        assert!(r.current().unwrap().rights().edit_at_start);
    }

    #[test]
    fn a_batch_playtest_worker_is_never_selected() {
        let mut r = Resolver::default();
        r.mark_worker(Some(500), Some(sock("worker")));
        assert_eq!(
            r.begin(Origin::Connected, sock("worker"), None)
                .unwrap_err(),
            Refused::Worker
        );
        assert_eq!(
            r.begin(Origin::Connected, sock("other"), Some(500))
                .unwrap_err(),
            Refused::Worker
        );
        assert_eq!(
            r.begin(Origin::Launched, sock("worker"), None).unwrap_err(),
            Refused::Worker
        );
        assert!(r.current().is_none());
        assert!(r.begin(Origin::Connected, sock("game"), Some(501)).is_ok());
    }
}
