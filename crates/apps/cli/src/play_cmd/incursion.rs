//! Own the child for one round or a direct play session.
//! Only the matching Ick binary runs the Director. No editor or lab boot.
use anyhow::{Context, Result, ensure};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod feedback;

// The first launch can include OS verification of a freshly linked Ick.
// An in-game attachment has already passed this preflight.
const COLD_START: Duration = Duration::from_secs(45);

const STOPPED: &str =
    "Incursion Director stopped. Objectives are paused. Exit and restart Incursion to play again.";

/// The app crate bakes the revision even when the caller supplied no
/// build environment. A missing revision must never pair two local builds.
fn identity(sha: &str) -> Result<String> {
    ensure!(
        (7..=64).contains(&sha.len())
            && sha.bytes().all(|c| c.is_ascii_hexdigit())
            && sha.bytes().any(|c| c != b'0'),
        "Incursion requires a known h2 build revision. Rebuild h2 and Ick (h2studio) from the same commit"
    );
    Ok(format!(
        "{} {} {} {} {} {sha}\n",
        starter_map::INCURSION_PROTOCOL,
        env!("CARGO_PKG_VERSION"),
        agent_proto::PROTOCOL,
        starter_map::VERSION,
        firefight_kit::KIT_VERSION
    ))
}

/// Only a verified child gets the acknowledgement that permits attachment.
fn acknowledge(expected: &str, hello: &str, mut pipe: impl Write) -> Result<()> {
    ensure!(
        hello == expected,
        "Incursion needs a matching Ick build (expected {:?}, received {:?}). Rebuild both binaries from the same commit",
        expected.trim_end(),
        hello.trim_end()
    );
    pipe.write_all(expected.as_bytes())
        .context("acknowledging the Incursion companion")?;
    Ok(())
}

enum Shutdown {
    GameReturned,
    Stop,
}

pub(super) struct Companion {
    stop: mpsc::Sender<Shutdown>,
    worker: Option<JoinHandle<Result<()>>>,
    votes: Arc<Mutex<Option<app::incursion_feedback::Guard>>>,
}

impl Companion {
    // The preflight child is never acknowledged. It cannot attach to
    // the menu's game. The round verifies its own child again.
    #[cfg(unix)]
    pub(super) fn preflight(data: &Path) -> Result<()> {
        let path = Self::endpoint()?;
        check_game(&path)?;
        let (child, want, hello) = Self::hello(&path, data, Some(0), None, COLD_START)?;
        let check = acknowledge(&want, &hello, std::io::sink());
        drop(child);
        check
    }

    fn endpoint() -> Result<std::path::PathBuf> {
        let path = boot::agent_glue::socket_from_env()
            .or_else(boot::agent_glue::discoverable_socket)
            .context(
                "Incursion requires the local game agent socket. Check H2_AGENT and the cache path",
            )?;
        ensure!(
            matches!(
                agent_proto::Endpoint::from(path.clone()),
                agent_proto::Endpoint::Unix(_)
            ),
            "Incursion requires a local game socket"
        );
        Ok(path)
    }

    fn hello(
        path: &Path,
        data: &Path,
        options: Option<u32>,
        feedback: Option<feedback::Feedback>,
        timeout: Duration,
    ) -> Result<(OwnedChild, String, String)> {
        let want = identity(app::BuildInfo::baked().sha)?;
        let mut command = crate::tools::studio::companion()?;
        let editor = command.get_program().to_owned();
        command
            .arg("--incursion-companion")
            .arg(path)
            .arg(data)
            .arg(std::process::id().to_string());
        if let Some(bits) = options {
            command.arg(bits.to_string());
        }
        let mut process = OwnedChild(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .context("starting the Incursion Ick companion")?,
        );
        let output = process
            .0
            .stdout
            .take()
            .context("missing Incursion companion output")?;
        let (ready, hello) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("incursion-hello".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                let mut line = String::new();
                if reader.by_ref().take(512).read_line(&mut line).is_ok() {
                    let _ = ready.send(line);
                }
                // Never strand a worker that logs on stdout after the handshake.
                if let Some(feedback) = feedback {
                    feedback.receive(reader, std::io::stderr());
                } else {
                    let _ = std::io::copy(&mut reader, &mut std::io::stderr());
                }
            })?;
        let hello = hello
            .recv_timeout(timeout)
            .with_context(|| format!("waiting for the Incursion build identity from {editor:?}"))?;
        Ok((process, want, hello))
    }

    pub fn start(data: &Path, banner: app::Banner, options: Option<u32>) -> Result<Self> {
        let path = Self::endpoint()?;
        ensure!(
            !path.exists()
                || matches!(
                    agent_proto::discover::probe(&path, Duration::from_secs(1)),
                    agent_proto::discover::Probe::Stale
                ),
            "Incursion game socket {} is already in use",
            path.display()
        );

        let feedback = feedback::Feedback::default();
        let (mut process, want, hello) =
            Self::hello(&path, data, options, Some(feedback.clone()), COLD_START)?;
        let pipe = process
            .0
            .stdin
            .as_mut()
            .context("missing Incursion companion input")?;
        acknowledge(&want, &hello, pipe)?;
        Self::monitor(data, banner, feedback, move |rx| supervise(process, rx))
    }

    // Invoked at the first owned gameplay boundary. No RPC, child handshake
    // or join on the guest thread. The socket already belongs to this game.
    #[cfg(unix)]
    pub(super) fn attach(data: &Path, banner: app::Banner, options: u32) -> Result<Self> {
        let root = data.to_owned();
        let feedback = feedback::Feedback::default();
        Self::monitor(data, banner, feedback.clone(), move |rx| {
            let path = Self::endpoint()?;
            let (mut process, want, hello) = Self::hello(
                &path,
                &root,
                Some(options),
                Some(feedback),
                Duration::from_secs(10),
            )?;
            // The player may have quit while Ick was starting. An unacknowledged
            // child has never been allowed to send any request to the game.
            if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return Ok(());
            }
            acknowledge(
                &want,
                &hello,
                process
                    .0
                    .stdin
                    .as_mut()
                    .context("missing Incursion companion input")?,
            )?;
            supervise(process, rx)
        })
    }

    fn monitor(
        data: &Path,
        banner: app::Banner,
        feedback: feedback::Feedback,
        run: impl FnOnce(Receiver<Shutdown>) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let root = data.join("director").join("incursion");
        let votes = app::incursion_feedback::install(move |like| feedback.vote(&root, like));
        let votes = Arc::new(Mutex::new(Some(votes)));
        let active = votes.clone();
        if banner
            .visible()
            .is_some_and(|notice| notice.text == STOPPED)
        {
            banner.set(None);
        }
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("incursion-companion".into())
            .spawn(move || {
                let result = run(rx);
                let playing = active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .is_some();
                if let Err(e) = &result {
                    eprintln!("play: Incursion Director failed: {e:#}");
                    if playing {
                        banner.set(Some(app::Notice {
                            kind: app::NoticeKind::Error,
                            text: STOPPED.into(),
                        }));
                    }
                }
                result
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
            votes,
        })
    }

    // The guest can return before the window closes (including the F5
    // screen). Only a successful guest return accounts for a lost socket.
    pub fn on_game_return(&self) -> impl FnOnce(&str) + use<> {
        let stop = self.stop.clone();
        move |outcome| {
            // Boot also returns a report for a deadlock or guest fault.
            if matches!(outcome, "HostStop" | "SliceLimit") || outcome.starts_with("Complete {") {
                let _ = stop.send(Shutdown::GameReturned);
            }
        }
    }

    pub fn finish(mut self) -> Result<()> {
        self.shutdown()
    }

    #[cfg(unix)]
    pub(super) fn stop_round(&self) {
        // Release input before the child drains, even when it is still
        // waiting for an RPC or the handshake.
        self.votes.lock().unwrap_or_else(|e| e.into_inner()).take();
        let _ = self.stop.send(Shutdown::Stop);
    }

    #[cfg(unix)]
    pub(super) fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn shutdown(&mut self) -> Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let _ = self.stop.send(Shutdown::Stop);
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("Incursion companion monitor failed"))?
    }
}

#[cfg(unix)]
fn check_game(path: &Path) -> Result<()> {
    use agent_proto::takeover;
    let mut client = agent_proto::Client::connect(path)?;
    client.set_timeout(Some(Duration::from_secs(5)))?;
    let info: takeover::Info =
        serde_json::from_value(client.call(takeover::INFO, serde_json::Value::Null)?)?;
    ensure!(
        info.window && info.pid == Some(std::process::id()),
        "Incursion requires this window's game socket"
    );
    Ok(())
}

impl Drop for Companion {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

struct OwnedChild(Child);

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) && self.0.kill().is_ok() {
            let deadline = Instant::now() + Duration::from_millis(500);
            while matches!(self.0.try_wait(), Ok(None)) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn supervise(mut child: OwnedChild, stop: Receiver<Shutdown>) -> Result<()> {
    loop {
        match stop.recv_timeout(Duration::from_millis(100)) {
            Err(RecvTimeoutError::Timeout) => {
                if let Some(status) = child.0.try_wait()? {
                    ensure!(status.success(), "Ick companion exited with {status}");
                    return Ok(());
                }
            }
            Ok(Shutdown::GameReturned) => {
                // A completed Director may already have closed the pipe.
                // Its exit status remains authoritative in either case.
                if let Some(pipe) = &mut child.0.stdin {
                    let _ = pipe.write_all(b"Q");
                }
                break;
            }
            Ok(Shutdown::Stop) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Allow the companion's seven-second drain to report its own error.
    shutdown_child(child, Duration::from_secs(8))
}

fn shutdown_child(mut child: OwnedChild, timeout: Duration) -> Result<()> {
    drop(child.0.stdin.take());
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.0.try_wait()? {
            ensure!(
                status.success(),
                "Ick companion exited during shutdown with {status}"
            );
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "Incursion companion shutdown timed out after {timeout:?}, forcing termination"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_normal_guest_return_confirms_socket_teardown() {
        let (stop, rx) = mpsc::channel();
        let companion = Companion {
            stop,
            worker: None,
            votes: Arc::default(),
        };
        for outcome in ["Deadlock { threads: [2] }", "Stopped { thread: 1 }"] {
            companion.on_game_return()(outcome);
            assert!(rx.try_recv().is_err());
        }
        for outcome in ["HostStop", "SliceLimit", "Complete { exits: {} }"] {
            companion.on_game_return()(outcome);
            assert!(matches!(rx.try_recv(), Ok(Shutdown::GameReturned)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn leaving_the_round_releases_votes_before_child_exit() {
        let (ready, waiting) = mpsc::channel();
        let (release, drain) = mpsc::channel();
        let child = Companion::monitor(
            Path::new("."),
            app::Banner::new(),
            feedback::Feedback::default(),
            move |stop| {
                assert!(matches!(stop.recv(), Ok(Shutdown::Stop)));
                ready.send(()).unwrap();
                drain.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(child.votes.lock().unwrap().is_some());
        child.stop_round();
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(child.votes.lock().unwrap().is_none());
        assert!(!child.finished());
        release.send(()).unwrap();
        child.finish().unwrap();
    }

    #[cfg(unix)]
    fn child(script: &str) -> OwnedChild {
        OwnedChild(
            std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    #[cfg(unix)]
    #[test]
    fn child_status_after_pipe_close_and_timeout_are_authoritative() {
        let run = |script| {
            let (tx, rx) = mpsc::channel();
            tx.send(Shutdown::GameReturned).unwrap();
            supervise(child(script), rx)
        };
        run(r#"read -r signal || :; test "$signal" = Q"#).unwrap();
        let failed = run("read -r signal || :; exit 23").unwrap_err();
        assert!(failed.to_string().contains("23"));
        let timeout = shutdown_child(child("exec sleep 30"), Duration::ZERO).unwrap_err();
        assert!(timeout.to_string().contains("timed out"));
    }

    #[test]
    fn only_a_matching_revision_gets_permission_to_attach() {
        let expected = identity("12abcde").unwrap();
        let mut reply = Vec::new();
        for stale in [
            identity("12abcdf").unwrap(),
            expected.replace("12abcde", "local"),
            expected.replace("12abcde", "unknown"),
            expected.replacen("incursion-native-", "incursion-stale-", 1),
            expected.trim_end().to_owned(),
        ] {
            assert!(acknowledge(&expected, &stale, &mut reply).is_err());
            assert!(reply.is_empty());
        }
        acknowledge(&expected, &expected, &mut reply).unwrap();
        assert_eq!(reply, expected.as_bytes());
        for sha in [
            "",
            "unknown",
            "local",
            "0000000",
            "xyz1234",
            "123456",
            "1234567\n",
        ] {
            assert!(identity(sha).is_err());
        }
    }
}
