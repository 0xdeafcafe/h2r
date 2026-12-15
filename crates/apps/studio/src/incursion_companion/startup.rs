//! Read-only startup on the private game socket. Only the Director can publish.
use super::{Shutdown, check_host, stopped};
use agent_proto::{CallError, Client, Endpoint};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

// Startup only reads the private endpoint. Keep typed transport errors here:
// an unanswered call during boot is retryable, an incompatible host is not.
enum Boot {
    Connected(agent_proto::ConnectionShutdown),
    Waiting(String),
    Gameplay,
    Paused,
    Finished(Result<()>),
}

fn probe(
    client: &mut Client,
    pid: u32,
    events: &mpsc::Sender<Boot>,
    cancel: &Receiver<()>,
    epoch: &mut Option<u64>,
) -> Result<()> {
    let mut checked = false;
    loop {
        // During loading this is answered on the socket thread. In contrast,
        // session.methods can sit queued until the next game boundary.
        let status = client
            .call(agent_proto::method::STATUS, Value::Null)
            .context("session.status")?;
        ensure!(
            status["protocol"] == agent_proto::PROTOCOL,
            "Incursion game agent protocol mismatch"
        );
        if status["at"]["phase"] != "gameplay" {
            let phase = status["at"]["phase"]
                .as_str()
                .context("missing game phase")?;
            let stage = status["load"]["stage"].as_str().unwrap_or(phase);
            events
                .send(Boot::Waiting(format!("waiting for gameplay ({stage})")))
                .ok();
        } else if status["at"]["paused"] == true {
            let _ = events.send(Boot::Paused);
        } else {
            let _ = events.send(Boot::Gameplay);
            if status["claimed"] == true {
                let _ = events.send(Boot::Waiting("another agent holds control".into()));
                if stopped_probe(cancel, Duration::from_millis(250)) {
                    return Ok(());
                }
                continue;
            }
            if !checked {
                // A menu launch attaches to an existing listener. Check its
                // owner on each fresh connection, once the guest can answer.
                let info: agent_proto::takeover::Info = serde_json::from_value(
                    client
                        .call(agent_proto::takeover::INFO, Value::Null)
                        .context("session.takeover_info")?,
                )?;
                ensure!(
                    info.window && info.pid == Some(pid),
                    "Incursion game process changed"
                );
                let methods = client
                    .call(agent_proto::method::METHODS, Value::Null)
                    .context("session.methods")?;
                let names: Vec<String> =
                    serde_json::from_value(methods).context("invalid session.methods response")?;
                for method in [
                    "edit.map",
                    "incursion.status",
                    "incursion.encounter",
                    "world.object",
                    "world.region.set",
                ] {
                    ensure!(
                        names.iter().any(|name| name == method),
                        "Incursion requires game method {method}"
                    );
                }
                checked = true;
            }
            if let Some(reason) = host_pending(client, epoch)? {
                events.send(Boot::Waiting(reason)).ok();
            } else {
                return Ok(());
            }
        }
        if stopped_probe(cancel, Duration::from_millis(250)) {
            return Ok(());
        }
    }
}

fn host_pending(client: &mut Client, epoch: &mut Option<u64>) -> Result<Option<String>> {
    let map = match client.call("edit.map", json!({})) {
        Ok(map) => map,
        Err(CallError::Rpc(e)) if e.code == agent_proto::code::UNAVAILABLE => {
            return Ok(Some(format!("waiting for the map ({})", e.message)));
        }
        Err(e) => return Err(e).context("edit.map"),
    };
    let at = &map["at"];
    if at["phase"] != "gameplay"
        || at["paused"] == true
        || at["map_ticks"].as_u64().unwrap_or(0) < 3
    {
        return Ok(Some(format!(
            "waiting for gameplay on {} ({})",
            map["name"], at["phase"]
        )));
    }
    let name = map["name"]
        .as_str()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    ensure!(
        name.eq_ignore_ascii_case("incursion") || name.eq_ignore_ascii_case("incursion.map"),
        "expected Incursion, got {name}"
    );
    let current = map["epoch"]
        .as_u64()
        .context("missing Incursion map epoch")?;
    ensure!(
        *epoch.get_or_insert(current) == current,
        "Incursion map epoch changed during startup"
    );
    match client.call("world.object", json!({"id":"player.0"})) {
        Ok(player)
            if player["object"]["id"] == "player.0" && !player["object"]["unit"].is_null() => {}
        Ok(_) => return Ok(Some("waiting for the local player".into())),
        Err(CallError::Rpc(e))
            if matches!(
                e.code,
                agent_proto::code::GONE | agent_proto::code::UNAVAILABLE
            ) =>
        {
            return Ok(Some(format!(
                "waiting for the local player ({})",
                e.message
            )));
        }
        Err(e) => return Err(e).context("world.object"),
    }
    let status = client
        .call("incursion.status", json!({"epoch":current,"index":1}))
        .context("incursion.status")?;
    check_host(&status, current)?;
    Ok(None)
}

fn stopped_probe(cancel: &Receiver<()>, wait: Duration) -> bool {
    !matches!(cancel.recv_timeout(wait), Err(RecvTimeoutError::Timeout))
}

fn retryable(error: &anyhow::Error) -> bool {
    match error.downcast_ref::<CallError>() {
        Some(CallError::Io(_)) => true,
        Some(CallError::Rpc(e)) => matches!(
            e.code,
            agent_proto::code::LOADING | agent_proto::code::SHUTDOWN
        ),
        _ => error.downcast_ref::<std::io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::TimedOut
            )
        }),
    }
}

fn boot_worker(
    endpoint: &Endpoint,
    pid: u32,
    events: &mpsc::Sender<Boot>,
    cancel: Receiver<()>,
) -> Result<()> {
    let mut backoff = Duration::from_millis(250);
    let mut epoch = None;
    loop {
        let attempt = Client::connect_to(endpoint)
            .context("opening game socket")
            .and_then(|mut client| {
                client.set_timeout(Some(Duration::from_secs(15)))?;
                if events
                    .send(Boot::Connected(client.shutdown_handle()?))
                    .is_err()
                {
                    return Ok(());
                }
                probe(&mut client, pid, events, &cancel, &mut epoch)
            });
        let Err(error) = attempt else { return Ok(()) };
        if !retryable(&error) {
            return Err(error);
        }
        // Never re-use a stream that could still carry a partial or late reply.
        if events
            .send(Boot::Waiting(format!("reconnecting ({error:#})")))
            .is_err()
            || stopped_probe(&cancel, backoff)
        {
            return Ok(());
        }
        backoff = (backoff * 2).min(Duration::from_secs(4));
    }
}

pub(super) fn ready(
    endpoint: &Endpoint,
    pid: u32,
    stop: &Receiver<Shutdown>,
    budget: Duration,
) -> Result<bool> {
    let (events, rx) = mpsc::channel();
    let (_cancel_on_return, cancel) = mpsc::channel();
    let address = endpoint.clone();
    std::thread::Builder::new()
        .name("incursion-probe".into())
        .spawn(move || {
            let result = boot_worker(&address, pid, &events, cancel);
            let _ = events.send(Boot::Finished(result));
        })?;
    let mut reason = "waiting for the game agent".to_string();
    let mut deadline: Option<Instant> = None;
    let mut remaining = budget;
    let mut socket: Option<agent_proto::ConnectionShutdown> = None;
    let mut notice = Instant::now() + Duration::from_secs(10);
    loop {
        let stopped = stopped(stop, Duration::ZERO).is_some();
        if stopped || deadline.is_some_and(|end| Instant::now() >= end) {
            if let Some(socket) = socket {
                let _ = socket.shutdown();
            }
            ensure!(
                stopped,
                "Incursion readiness at {endpoint} timed out after gameplay began: {reason}"
            );
            return Ok(false);
        }
        if Instant::now() >= notice {
            eprintln!("play: Incursion startup: {reason}");
            notice = Instant::now() + Duration::from_secs(30);
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Boot::Connected(handle)) => socket = Some(handle),
            Ok(Boot::Waiting(progress)) => {
                reason = progress;
            }
            Ok(Boot::Paused) => {
                if let Some(end) = deadline.take() {
                    remaining = end.saturating_duration_since(Instant::now());
                }
                reason = "waiting for the game to resume".into();
            }
            Ok(Boot::Gameplay) => {
                if deadline.is_none() {
                    reason = "checking native host readiness".into();
                    deadline = Some(Instant::now() + remaining);
                }
            }
            Ok(Boot::Finished(result)) => return result.map(|()| true),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                bail!("Incursion startup worker exited unexpectedly")
            }
        }
    }
}

#[cfg(all(test, unix))]
mod startup_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn slow_agent_io_is_retryable_but_protocol_errors_and_host_refusals_are_not() {
        for kind in [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut] {
            let error = anyhow::Error::new(CallError::Io(kind.into())).context("session.status");
            assert!(retryable(&error));
        }
        let refused = agent_proto::RpcError::new(agent_proto::code::MISMATCH, "different map");
        assert!(!retryable(&anyhow::Error::new(CallError::Rpc(refused))));
        assert!(!retryable(&anyhow::Error::new(CallError::Protocol(
            "invalid reply".into()
        ))));
    }

    struct Fake(UnixListener, PathBuf);

    impl Fake {
        fn bind() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "inc-{}-{}.sock",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            Self(UnixListener::bind(&path).unwrap(), path)
        }

        fn accept(&self) -> BufReader<UnixStream> {
            let stream = self.0.accept().unwrap().0;
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            BufReader::new(stream)
        }

        fn endpoint(&self) -> Endpoint {
            Endpoint::Unix(self.1.clone())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.1);
        }
    }

    fn request(stream: &mut BufReader<UnixStream>, method: &str) -> Value {
        let mut line = String::new();
        stream.read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["method"], method);
        request["id"].clone()
    }

    fn answer(stream: &mut BufReader<UnixStream>, method: &str, result: Value) {
        let id = request(stream, method);
        writeln!(
            stream.get_mut(),
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":result})
        )
        .unwrap();
    }

    fn gameplay(stream: &mut BufReader<UnixStream>) {
        answer(
            stream,
            "session.status",
            json!({"at":{"phase":"gameplay"},"protocol":agent_proto::PROTOCOL}),
        );
        answer(
            stream,
            agent_proto::takeover::INFO,
            json!({"window":true,"pid":42}),
        );
    }

    #[test]
    fn another_game_at_the_same_socket_cannot_receive_the_director() {
        let game = Fake::bind();
        let endpoint = game.endpoint();
        let (_tx, stop) = mpsc::channel();
        let server = std::thread::spawn(move || gameplay(&mut game.accept()));
        let error = ready(&endpoint, 17, &stop, Duration::from_secs(3)).unwrap_err();
        assert!(
            error.to_string().contains("game process changed"),
            "{error:#}"
        );
        server.join().unwrap();
    }

    fn map(stream: &mut BufReader<UnixStream>, epoch: u64) {
        gameplay(stream);
        answer(
            stream,
            "session.methods",
            json!([
                "edit.map",
                "incursion.status",
                "incursion.encounter",
                "world.object",
                "world.region.set"
            ]),
        );
        answer(
            stream,
            "edit.map",
            json!({"at":{"phase":"gameplay","map_ticks":5},"epoch":epoch,"name":"incursion.map"}),
        );
    }

    #[test]
    fn loading_and_pause_can_outlast_the_budget_and_control_must_be_free() {
        let game = Fake::bind();
        let endpoint = game.endpoint();
        let (_tx, stop) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = game.accept();
            for phase in ["loading", "gameplay", "gameplay", "gameplay"] {
                answer(
                    &mut socket,
                    "session.status",
                    json!({
                        "at":{"phase":phase,"paused":phase=="gameplay"},
                        "protocol":agent_proto::PROTOCOL
                    }),
                );
            }
            answer(
                &mut socket,
                "session.status",
                json!({
                    "at":{"phase":"gameplay"}, "claimed":true, "protocol":agent_proto::PROTOCOL
                }),
            );
            map(&mut socket, 1);
            answer(
                &mut socket,
                "world.object",
                json!({"object":{"id":"player.0","unit":42}}),
            );
            answer(
                &mut socket,
                "incursion.status",
                json!({"epoch":1,"index":1,"phase":"inactive","traversal_ready":true,"ready":true,"native_ready":true}),
            );
        });
        assert!(ready(&endpoint, 42, &stop, Duration::from_millis(500)).unwrap());
        server.join().unwrap();
    }

    #[test]
    fn a_stale_player_read_reconnects_without_accepting_a_different_host() {
        let game = Fake::bind();
        let endpoint = game.endpoint();
        let (_tx, stop) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = game.accept();
            map(&mut socket, 1);
            request(&mut socket, "world.object");
            drop(socket);
            map(&mut game.accept(), 2);
        });
        let error = ready(&endpoint, 42, &stop, Duration::from_secs(3)).unwrap_err();
        assert!(error.to_string().contains("epoch changed"), "{error:#}");
        server.join().unwrap();
    }

    #[test]
    fn parent_exit_interrupts_a_stalled_status_call() {
        let game = Fake::bind();
        let endpoint = game.endpoint();
        let (tx, stop) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = game.accept();
            request(&mut socket, "session.status");
            tx.send(Shutdown::GameReturned).unwrap();
            assert_eq!(socket.read(&mut [0]).unwrap(), 0);
        });
        assert!(!ready(&endpoint, 42, &stop, Duration::from_secs(120)).unwrap());
        server.join().unwrap();
    }

    #[test]
    fn stalled_methods_after_gameplay_hit_the_readiness_deadline() {
        let game = Fake::bind();
        let endpoint = game.endpoint();
        let (_tx, stop) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = game.accept();
            gameplay(&mut socket);
            request(&mut socket, "session.methods");
            assert_eq!(socket.read(&mut [0]).unwrap(), 0);
        });
        let error = ready(&endpoint, 42, &stop, Duration::from_millis(200)).unwrap_err();
        assert!(
            error.to_string().contains("timed out after gameplay"),
            "{error:#}"
        );
        server.join().unwrap();
    }
}
