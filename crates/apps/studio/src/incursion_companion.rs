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

fn stopped(stop: &Receiver<()>) -> bool {
    !matches!(
        stop.recv_timeout(Duration::from_millis(100)),
        Err(RecvTimeoutError::Timeout)
    )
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

fn ready(endpoint: &Endpoint, stop: &Receiver<()>) -> Result<bool> {
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut reason = "waiting for the game agent".to_string();
    let mut connection = None;
    while !stopped(stop) {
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
        let status = game
            .call("incursion.status", json!({"epoch":epoch,"index":1}))
            .map_err(anyhow::Error::msg)?;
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
        "incursion-native-v2 {} {} {} {} {sha}\n",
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
            let _ = std::io::stdin().read(&mut [0u8]);
            let _ = tx.send(());
        })?;
    boot::install_tag_definitions();
    if !ready(&endpoint, &stop)? {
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
        if stopped(&stop) {
            director.stop();
            return Ok(());
        }
    }
    let result = director.status();
    if result["state"] != "completed" {
        bail!(
            "Incursion Director: {}",
            result["error"].as_str().unwrap_or("unexpected stop")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
