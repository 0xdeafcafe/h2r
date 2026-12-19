//! Direct play owns the game and sends us its one local endpoint. This entry
//! never opens an editor, creates a host or searches for a game to control.
mod startup;

use crate::director::live::{Config, Force, Handle, MenuOptions};
use agent_proto::Endpoint;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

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

/// Announce our own baked revision. Do not touch the socket until the
/// launching h2 has verified the entire line and echoed it on its pipe.
fn handshake(sha: &str, mut input: impl Read, mut output: impl Write) -> Result<()> {
    ensure!(
        (7..=64).contains(&sha.len())
            && sha.bytes().all(|c| c.is_ascii_hexdigit())
            && sha.bytes().any(|c| c != b'0'),
        "Incursion requires a known h2studio build revision"
    );
    let hello = format!(
        "{} {} {} {} {} {sha}\n",
        starter_map::INCURSION_PROTOCOL,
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

fn menu_options(arg: Option<&str>) -> Result<MenuOptions> {
    let Some(text) = arg else {
        return Ok(MenuOptions::default());
    };
    ensure!(
        text.bytes().all(|b| b.is_ascii_digit()),
        "expected decimal Incursion menu options"
    );
    let bits = text
        .parse::<u32>()
        .context("invalid Incursion menu options")?;
    MenuOptions::try_from(bits).map_err(anyhow::Error::msg)
}

/// What h2 passes after the pid: the menu options, then `--seed N` and
/// `--force LIST` from `h2 play --level incursion`.
#[derive(Debug, Default, PartialEq)]
struct Launch {
    menu: MenuOptions,
    seed: Option<u32>,
    force: Force,
}

fn launch(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Launch> {
    let args = args
        .into_iter()
        .map(|a| a.into_string().map_err(|_| anyhow::anyhow!("invalid Incursion companion argument")))
        .collect::<Result<Vec<_>>>()?;
    let mut rest = args.iter().map(String::as_str).peekable();
    let options = rest.next_if(|a| !a.starts_with("--"));
    let mut out = Launch { menu: menu_options(options)?, ..Launch::default() };
    while let Some(flag) = rest.next() {
        let value = rest.next().with_context(|| format!("{flag} needs a value"))?;
        match flag {
            "--seed" if out.seed.is_none() => {
                ensure!(value.bytes().all(|b| b.is_ascii_digit()), "expected a decimal Incursion seed");
                out.seed = Some(value.parse().context("the Incursion seed must fit in 32 bits")?);
            }
            "--force" if !out.force.any() => {
                out.force = Force::parse(value).map_err(anyhow::Error::msg)?;
            }
            _ => bail!("unexpected Incursion companion argument {flag}"),
        }
    }
    Ok(out)
}

/// Run the companion selected by the launcher's `--incursion-companion` mode.
pub fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let endpoint = Endpoint::Unix(PathBuf::from(args.next().context("missing game socket")?));
    let data = PathBuf::from(args.next().context("missing game data root")?);
    let pid = args
        .next()
        .context("missing game pid")?
        .to_str()
        .context("invalid game pid")?
        .parse::<std::num::NonZeroU32>()?
        .get();
    let Launch { menu, seed, force } = launch(args)?;
    handshake(
        ::app::BuildInfo::baked().sha,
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
    if !startup::ready(&endpoint, pid, &stop, Duration::from_secs(120))?
        || stopped(&stop, Duration::ZERO).is_some()
    {
        return Ok(());
    }
    let time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos();
    let run_id = format!("play-{}-{time}", std::process::id());
    let seed = seed.unwrap_or_else(|| RandomState::new().hash_one(&run_id) as u32);
    let dir = data.join("director").join("incursion").join(&run_id);
    eprintln!(
        "play: neural Incursion with native crews, responsive ranking, seed {seed}{}, trace {}",
        if force.any() { format!(", forcing {}", json!(force)) } else { String::new() },
        dir.display()
    );
    let mut director = Handle::default();
    director
        .start_with_actions(
            endpoint,
            Config {
                run_id,
                dir,
                neural_seed: Some(seed),
                force,
                menu: menu.with_forced_coast(force.island, force.causeway).with_forced_delta(force.delta),
                traversal: true,
                native: true,
                ..Config::default()
            },
            Some(|action| {
                let _ = writeln!(std::io::stdout().lock(), "incursion-action {action}");
            }),
        )
        .map_err(anyhow::Error::msg)?;
    while director.running() {
        if let Some(reason) = stopped(&stop, Duration::from_millis(100)) {
            return final_status(&drain(director)?, Some(reason), &stop);
        }
    }
    let status = director.status();
    if let Some(line) = summary_line(&status) {
        eprintln!("{line}");
    }
    final_status(&status, None, &stop)
}

// The extraction's Merit summary, as the log's one closing line.
fn summary_line(status: &Value) -> Option<String> {
    let s = status.get("summary")?;
    let legs: Vec<_> = s["destinations"]
        .as_array()?
        .iter()
        .map(|d| format!("{}:{}{}", d["index"], d["merit"], if d["objective"] == true { "" } else { " (skipped)" }))
        .collect();
    Some(format!(
        "play: Incursion extraction complete, seed {}, {} Merit [{}], {} objectives, {} deaths, {}s",
        s["seed"], s["merit"], legs.join(", "), s["objectives"], s["deaths"], s["seconds"]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_and_force_follow_the_menu_options_in_any_order() {
        let args = |list: &[&str]| launch(list.iter().map(|s| std::ffi::OsString::from(*s)));
        assert_eq!(args(&[]).unwrap(), Launch::default());
        let full = args(&["5", "--seed", "42", "--force", "warthog,island"]).unwrap();
        assert_eq!(full.menu, MenuOptions::try_from(5).unwrap());
        assert_eq!(full.seed, Some(42));
        assert!(full.force.warthog && full.force.island && !full.force.carrier);
        let reordered = args(&["--force", "carrier", "--seed", "4294967295"]).unwrap();
        assert_eq!((reordered.menu, reordered.seed), (MenuOptions::default(), Some(u32::MAX)));
        assert!(reordered.force.carrier);
        for bad in [
            &["--seed"][..],
            &["--seed", "-1"],
            &["--seed", "4294967296"],
            &["--seed", "0x10"],
            &["--seed", "1", "--seed", "2"],
            &["--force", "boat"],
            &["0", "1"],
            &["--speed", "2"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn each_force_sets_only_its_own_delivery_bits() {
        let force = |list| Force::parse(list).unwrap();
        assert_eq!(Force::parse("").unwrap(), Force::default());
        assert!(Force::parse("pelican,jet").unwrap_err().contains("causeway"));
        for name in starter_map::INCURSION_FORCES {
            assert!(force(name).any(), "{name}");
        }
        // Seed 0 has no delivery of its own; seed 1 keeps its other bits.
        for seed in [0, 1, 0xffff_ff00] {
            assert_eq!(force("pelican").arrival(seed), seed | 4);
            assert_eq!(force("warthog").arrival(seed), seed | 0x14);
            assert_eq!(force("marine").arrival(seed), seed | 0x34);
            for other in ["island", "causeway", "carrier"] {
                assert_eq!(force(other).arrival(seed), seed);
            }
        }
    }

    #[test]
    fn the_log_closes_with_the_extraction_summary() {
        assert_eq!(summary_line(&json!({"state":"completed"})), None);
        let status = json!({"summary":{"seed":42,"merit":600,"objectives":1,"deaths":2,"seconds":95,
            "destinations":[{"index":1,"merit":600,"objective":true},{"index":2,"merit":0,"objective":false}]}});
        assert_eq!(
            summary_line(&status).unwrap(),
            "play: Incursion extraction complete, seed 42, 600 Merit [1:600, 2:0 (skipped)], 1 objectives, 2 deaths, 95s"
        );
    }

    #[test]
    fn menu_options_are_optional_and_bounded() {
        assert_eq!(menu_options(None).unwrap(), MenuOptions::default());
        for word in 0u32..12 {
            assert_eq!(
                menu_options(Some(&word.to_string())).unwrap(),
                MenuOptions::try_from(word).unwrap()
            );
        }
        for bad in ["", "+1", "0x04", "-1", "12", "16", "4294967296"] {
            assert!(menu_options(Some(bad)).is_err());
        }
    }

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
