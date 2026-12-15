//! Own the child from before the game opens until the window returns.
//! Only the matching Ick binary runs the Director. No editor or lab boot.
use anyhow::{Context, Result, ensure};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod feedback;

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
        "incursion-native-v4 {} {} {} {} {sha}\n",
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
}

impl Companion {
    // The preflight child is never acknowledged. It cannot attach to
    // the menu's game. The relaunched game verifies its own child again.
    #[cfg(unix)]
    pub(super) fn preflight(data: &Path) -> Result<()> {
        let path = Self::endpoint()?;
        let (child, want, hello) = Self::hello(&path, data, Some(0), None)?;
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
    ) -> Result<(OwnedChild, String, String)> {
        let want = identity(app::BuildInfo::baked().sha)?;
        let mut command = crate::tools::studio::companion()?;
        let editor = command.get_program().to_owned();
        command.arg("--incursion-companion").arg(path).arg(data);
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
            .recv_timeout(Duration::from_secs(10))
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
        let (mut process, want, hello) = Self::hello(&path, data, options, Some(feedback.clone()))?;
        let pipe = process
            .0
            .stdin
            .as_mut()
            .context("missing Incursion companion input")?;
        acknowledge(&want, &hello, pipe)?;
        let root = data.join("director").join("incursion");
        let votes = app::incursion_feedback::install(move |like| feedback.vote(&root, like));
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("incursion-companion".into())
            .spawn(move || {
                let result = supervise(process, rx);
                drop(votes);
                if let Err(e) = &result {
                    eprintln!("play: Incursion Director failed: {e:#}");
                    banner.set(Some(app::Notice {
                        kind: app::NoticeKind::Error,
                        text: "Incursion Director stopped. Objectives are paused. Exit and restart Incursion to play again.".into(),
                    }));
                }
                result
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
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
            expected.replace("native-v4", "native-v3"),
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
