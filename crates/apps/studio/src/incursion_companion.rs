//! Direct play owns the game and sends us its one local endpoint. This entry
//! never opens an editor, creates a host or searches for a game to control.
use agent_proto::Endpoint;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};
use studio::director::{
    live::{Config, Handle},
    obs::{ClientLink, GameLink},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shutdown {
    GameReturned,
    ParentGone,
}

fn stopped(stop: &Receiver<Shutdown>, wait: Duration) -> Option<Shutdown> {
    match stop.recv_timeout(wait) {
        Ok(reason) => Some(reason),
        Err(RecvTimeoutError::Disconnected) => Some(Shutdown::ParentGone),
        Err(RecvTimeoutError::Timeout) => None,
    }
}

fn check_host(status: &Value, epoch: u64) -> Result<()> {
    ensure!(
        status["epoch"] == epoch && status["index"] == 1 && status["phase"] == "inactive",
        "expected a fresh private Incursion host at epoch {epoch}"
    );
    ensure!(
        status["ready"] == true && status["traversal_ready"] == true,
        "{}",
        status["refusal"]
            .as_str()
            .unwrap_or("Incursion requires a private host with zero bots")
    );
    ensure!(
        status["native_ready"] == true,
        "native Incursion unavailable: {}",
        status["native_refusal"]
            .as_str()
            .unwrap_or("missing native readiness")
    );
    Ok(())
}

fn ready(endpoint: &Endpoint, stop: &Receiver<Shutdown>) -> Result<bool> {
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut reason = "waiting for the game agent".to_string();
    let mut connection = None;
    while stopped(stop, Duration::from_millis(100)).is_none() {
        ensure!(
            Instant::now() < deadline,
            "Incursion startup at {endpoint} timed out: {reason}"
        );
        if connection.is_none() {
            match ClientLink::connect(endpoint) {
                Err(e) => {
                    reason = e;
                    continue;
                }
                Ok(game) => {
                    for method in [
                        "edit.map",
                        "incursion.status",
                        "incursion.encounter",
                        "world.object",
                        "world.region.set",
                    ] {
                        ensure!(game.has(method), "Incursion requires game method {method}");
                    }
                    connection = Some(game);
                }
            }
        }
        let Some(game) = connection.as_mut() else {
            continue;
        };
        let map = match game.call("edit.map", json!({})) {
            Ok(map) => map,
            Err(e) => {
                reason = e;
                connection = None;
                continue;
            }
        };
        let at = &map["at"];
        if at["phase"] != "gameplay"
            || at["paused"] == true
            || at["map_ticks"].as_u64().unwrap_or(0) < 3
        {
            reason = format!("waiting for gameplay on {} ({})", map["name"], at["phase"]);
            continue;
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
        let epoch = map["epoch"]
            .as_u64()
            .context("missing Incursion map epoch")?;
        match game.call("world.object", json!({"id":"player.0"})) {
            Ok(player)
                if player["object"]["id"] == "player.0" && !player["object"]["unit"].is_null() => {}
            Ok(_) => {
                reason = "waiting for the local player".into();
                continue;
            }
            Err(e) => {
                reason = e;
                continue;
            }
        }
        let status = match game.call("incursion.status", json!({"epoch":epoch,"index":1})) {
            Ok(status) => status,
            Err(error) => {
                final_failure(&error, None, stop)?;
                return Ok(false);
            }
        };
        check_host(&status, epoch)?;
        return Ok(true);
    }
    Ok(false)
}

/// Announce our own baked revision. Do not touch the socket until the
/// launching h2 has verified the entire line and echoed it on its pipe.
fn handshake(sha: &str, mut input: impl Read, mut output: impl Write) -> Result<()> {
    ensure!(
        (7..=64).contains(&sha.len())
            && sha.bytes().all(|c| c.is_ascii_hexdigit())
            && sha.bytes().any(|c| c != b'0'),
        "Incursion requires a known h2-editor build revision"
    );
    let hello = format!(
        "incursion-native-v3 {} {} {} {} {sha}\n",
        env!("CARGO_PKG_VERSION"),
        agent_proto::PROTOCOL,
        starter_map::VERSION,
        firefight_kit::KIT_VERSION
    );
    output.write_all(hello.as_bytes())?;
    output.flush()?;
    let mut reply = vec![0; hello.len()];
    input
        .read_exact(&mut reply)
        .context("h2 did not confirm the Incursion build identity")?;
    ensure!(
        reply == hello.as_bytes(),
        "Incursion build identity mismatch"
    );
    Ok(())
}

// ClientLink exposes strings. Only recognize an agent shutdown or socket
// loss, including the native retirement wrapper. A real failure in either
// half of a compound error must survive a simultaneous game exit.
fn disconnected(error: &str) -> bool {
    error.split(". Cleanup failed: ").all(|cause| {
        let call = if let Some(retirement) =
            cause.strip_prefix("native retirement unconfirmed for index ")
        {
            let Some((_, call)) = retirement.split_once(": ") else {
                return false;
            };
            call
        } else {
            cause
        };
        let Some((method, message)) = call.split_once(": ") else {
            return false;
        };
        if !method.contains('.') || method.contains(char::is_whitespace) {
            return false;
        }
        if matches!(
            message,
            "the game is exiting" | "the game closed the connection"
        ) {
            return true;
        }
        // Match the exact platform I/O error, never a message merely
        // containing a disconnect alongside a separate failure.
        message
            .strip_suffix(')')
            .and_then(|m| m.rsplit_once(" (os error "))
            .and_then(|(_, code)| code.parse::<i32>().ok())
            .map(std::io::Error::from_raw_os_error)
            .is_some_and(|e| {
                matches!(
                    e.kind(),
                    std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
                ) && e.to_string() == message
            })
    })
}

fn final_failure(error: &str, reason: Option<Shutdown>, stop: &Receiver<Shutdown>) -> Result<()> {
    // Boot closes the agent before returning its report. Give that report a
    // chance to arrive, but never turn an EOF from a crashed parent into OK.
    if disconnected(error)
        && reason.or_else(|| stopped(stop, Duration::from_secs(3))) == Some(Shutdown::GameReturned)
    {
        eprintln!("play: Incursion game ended before the final agent reply: {error}");
        return Ok(());
    }
    bail!("Incursion Director: {error}")
}

fn final_status(result: &Value, reason: Option<Shutdown>, stop: &Receiver<Shutdown>) -> Result<()> {
    match result["state"].as_str() {
        Some("completed") => Ok(()),
        Some("stopped") if reason.is_some() => Ok(()),
        Some("failed") => final_failure(
            result["error"].as_str().unwrap_or("worker failed"),
            reason,
            stop,
        ),
        _ => bail!(
            "Incursion Director ended in unexpected state {}",
            result["state"]
        ),
    }
}

// Handle::drop joins the worker. Keep the join and the stop lock on the
// draining thread so even an orphaned companion has a shutdown deadline.
fn drain(director: Handle) -> Result<Value> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("incursion-drain".into())
        .spawn(move || {
            director.stop();
            while director.running() {
                std::thread::sleep(Duration::from_millis(20));
            }
            let result = director.status();
            drop(director);
            let _ = tx.send(result);
        })?;
    rx.recv_timeout(Duration::from_secs(7))
        .context("waiting for final Incursion Director status")
}

pub(super) fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let endpoint = Endpoint::Unix(PathBuf::from(args.next().context("missing game socket")?));
    let data = PathBuf::from(args.next().context("missing game data root")?);
    ensure!(
        args.next().is_none(),
        "unexpected Incursion companion arguments"
    );
    handshake(
        app::BuildInfo::baked().sha,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    )?;
    let (tx, stop) = mpsc::channel();
    std::thread::Builder::new()
        .name("incursion-parent".into())
        .spawn(move || {
            let mut byte = [0u8];
            let reason = if std::io::stdin().read_exact(&mut byte).is_ok() && byte == *b"Q" {
                Shutdown::GameReturned
            } else {
                Shutdown::ParentGone
            };
            let _ = tx.send(reason);
        })?;
    boot::install_tag_definitions();
    if !ready(&endpoint, &stop)? || stopped(&stop, Duration::ZERO).is_some() {
        return Ok(());
    }
    let time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos();
    let run_id = format!("play-{}-{time}", std::process::id());
    let seed = RandomState::new().hash_one(&run_id) as u32;
    let dir = data.join("director").join("incursion").join(&run_id);
    eprintln!(
        "play: neural Incursion with native crews, seed {seed}, trace {}",
        dir.display()
    );
    let mut director = Handle::default();
    director
        .start(
            endpoint,
            Config {
                run_id,
                dir,
                neural_seed: Some(seed),
                traversal: true,
                native: true,
                ..Config::default()
            },
        )
        .map_err(anyhow::Error::msg)?;
    while director.running() {
        if let Some(reason) = stopped(&stop, Duration::from_millis(100)) {
            return final_status(&drain(director)?, Some(reason), &stop);
        }
    }
    final_status(&director.status(), None, &stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_must_reach_a_successful_terminal_state() {
        let (_tx, rx) = mpsc::channel();
        let reason = Some(Shutdown::GameReturned);
        for state in ["completed", "stopped"] {
            final_status(&json!({"state":state}), reason, &rx).unwrap();
        }
        assert!(final_status(&json!({"state":"stopping"}), reason, &rx).is_err());
        assert!(final_status(&json!({"state":"stopped"}), None, &rx).is_err());
        let error = "native retirement unconfirmed for index 2, commit 33: native erase failed";
        let failed = json!({"state":"failed","error":error});
        assert!(
            final_status(&failed, reason, &rx)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }

    #[test]
    fn only_confirmed_game_exit_explains_a_pure_disconnect() {
        let (tx, rx) = mpsc::channel();
        let lost = "session.when: the game is exiting";
        let retired = "native retirement unconfirmed for index 2, commit 33: incursion.encounter: the game closed the connection";
        #[cfg(unix)]
        assert!(disconnected(&format!(
            "incursion.encounter: {}",
            std::io::Error::from_raw_os_error(32)
        )));
        let both = format!("{lost}. Cleanup failed: {retired}");
        let failure = |error: &str| json!({"state":"failed","error":error});
        assert!(final_status(&failure(&both), Some(Shutdown::ParentGone), &rx).is_err());
        // The socket may close just before boot returns to the CLI.
        tx.send(Shutdown::GameReturned).unwrap();
        final_status(&failure(&both), None, &rx).unwrap();
        for error in [
            format!("invalid native roster. Cleanup failed: {retired}"),
            format!("{lost}. Cleanup failed: native erase failed"),
            "incursion.encounter: timed out".into(),
            "session.when: Broken pipe (os error 32). Cleanup failed: native erase failed".into(),
            "incursion.encounter: missing native retirement receipt".into(),
        ] {
            assert!(final_status(&failure(&error), Some(Shutdown::GameReturned), &rx).is_err());
        }
    }

    #[test]
    fn attachment_requires_acknowledgement_of_this_baked_revision() {
        let mut hello = Vec::new();
        assert!(handshake("12abcde", &[][..], &mut hello).is_err());
        assert!(hello.ends_with(b" 12abcde\n"));
        assert!(handshake("12abcde", hello.as_slice(), std::io::sink()).is_ok());
        assert!(handshake("12abcd0", hello.as_slice(), std::io::sink()).is_err());
        for sha in ["unknown", "local", "", "0000000", "1234xyz"] {
            let mut out = Vec::new();
            assert!(handshake(sha, &[][..], &mut out).is_err());
            assert!(out.is_empty());
        }
    }

    #[test]
    fn only_a_fresh_native_host_on_the_requested_epoch_can_start() {
        let mut host =
            json!({"epoch":7,"index":1,"phase":"inactive","traversal_ready":true,"ready":true});
        assert!(check_host(&host, 7).is_err());
        host["native_ready"] = json!(false);
        host["native_refusal"] = json!("missing class");
        assert!(
            check_host(&host, 7)
                .unwrap_err()
                .to_string()
                .contains("missing class")
        );
        host["native_ready"] = json!(true);
        assert!(check_host(&host, 7).is_ok());
        assert!(check_host(&host, 8).is_err());
        host["phase"] = json!("active");
        assert!(check_host(&host, 7).is_err());
    }
}
