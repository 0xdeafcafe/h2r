//! Direct play's Director: one neural run on the game this process is.
//! The game hands it a [`Game`] (its own agent, in-process) and the
//! [`Launch`] the player chose; it never opens an editor, creates a host
//! or searches for a game to control.
mod startup;

use crate::director::live::{ActionSink, Config, Force, Handle, MenuOptions};
use crate::director::obs::Game;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

/// Why the game asked the Director to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shutdown {
    /// The game returned normally; a lost connection is expected.
    GameReturned,
    /// The player left the round, or the owner dropped the sender.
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
// draining thread so even a Director whose owner is gone has a shutdown deadline.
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

/// What the player chose for one run: the Incursion menu's options, and
/// `h2 play --level incursion --seed N --incursion-force LIST`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    /// The game's data root; traces go under `director/incursion/<run>`.
    pub data: PathBuf,
    pub menu: MenuOptions,
    pub seed: Option<u32>,
    pub force: Force,
    /// The disc the game runs from: Delta destinations are laid on its
    /// retail ground (`retail_ground`). `None` keeps procedural ground.
    pub disc: Option<PathBuf>,
}

impl Launch {
    /// The menu's option bits (`incursion_menu::Choice::options`) and
    /// the forced features by name ([`starter_map::INCURSION_FORCES`]).
    pub fn new(data: PathBuf, menu: Option<u32>, seed: Option<u32>, force: &[&str]) -> Result<Self> {
        let menu = menu
            .map(MenuOptions::try_from)
            .transpose()
            .map_err(anyhow::Error::msg)?
            .unwrap_or_default();
        let force = Force::parse(&force.join(",")).map_err(anyhow::Error::msg)?;
        Ok(Self { data, menu, seed, force, disc: None })
    }
}

/// Runs one Director on `game` until it completes or `stop` says the game
/// returned or the player left. `on_action` gets each action the player
/// can rate.
pub fn run(game: Game, launch: Launch, stop: Receiver<Shutdown>, on_action: ActionSink) -> Result<()> {
    let Launch { data, menu, seed, force, disc } = launch;
    if !startup::ready(&game, &stop, Duration::from_secs(120))?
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
    // Only a forced Delta run lays Delta destinations (`gate::force_biome`),
    // and a forced coast run its coast on the beach family's ground.
    if let Some(disc) = disc.as_ref() {
        use studio_director::director::live::place::region::retail_ground::Style;
        if force.delta {
            retail_ground(disc, &data, Style::Delta);
        }
        if force.island || force.causeway {
            retail_ground(disc, &data, Style::Beach);
        }
    }
    let mut director = Handle::default();
    director
        .start_with_actions(
            game,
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
            Some(on_action),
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

/// Reads the disc's ground of `style` (or the cache of it under `data`)
/// and installs it, so that style's destinations are laid on retail
/// ground. A disc that cannot be read leaves them procedural, and says why.
fn retail_ground(disc: &std::path::Path, data: &std::path::Path, style: studio_director::director::live::place::region::retail_ground::Style) {
    use studio_director::director::live::place::region::{retail_disc, retail_field};
    let started = std::time::Instant::now();
    let mut log = |line: String| eprintln!("play: retail ground: {line}");
    let name = style.name();
    match retail_disc::load(disc, data, style, &mut log) {
        Ok(windows) if !windows.is_empty() => {
            eprintln!("play: retail ground: {} {name} windows in {:.1}s", windows.len(), started.elapsed().as_secs_f32());
            retail_field::install(Some(retail_field::Library::new(style, windows)));
        }
        Ok(_) => eprintln!("play: retail ground: no {name} windows on the disc; {name} stays procedural"),
        Err(why) => eprintln!("play: retail ground: {why}; {name} stays procedural"),
    }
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
    fn a_launch_takes_the_menu_bits_and_forces_by_name() {
        let launch = |menu, force: &[&str]| Launch::new(PathBuf::new(), menu, Some(42), force);
        assert_eq!(launch(None, &[]).unwrap().menu, MenuOptions::default());
        let full = launch(Some(5), &["warthog", "island"]).unwrap();
        assert_eq!(full.menu, MenuOptions::try_from(5).unwrap());
        assert_eq!(full.seed, Some(42));
        assert!(full.force.warthog && full.force.island && !full.force.carrier);
        assert!(launch(None, &["boat"]).is_err());
        for word in 0u32..12 {
            assert_eq!(launch(Some(word), &[]).unwrap().menu, MenuOptions::try_from(word).unwrap());
        }
        for bad in [12, 16, u32::MAX] {
            assert!(launch(Some(bad), &[]).is_err());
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
