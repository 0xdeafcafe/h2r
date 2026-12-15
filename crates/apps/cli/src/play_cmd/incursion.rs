//! Own the child from before the game opens until the window returns.
//! Only the matching Studio binary runs the Director. No editor or lab boot.
use anyhow::{Context, Result, bail, ensure};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(super) struct Companion {
    stop: mpsc::Sender<()>,
    worker: Option<JoinHandle<Result<()>>>,
}

impl Companion {
    pub fn start(data: &Path, closer: app::Closer) -> Result<Self> {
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
        ensure!(
            !path.exists()
                || matches!(
                    agent_proto::discover::probe(&path, Duration::from_secs(1)),
                    agent_proto::discover::Probe::Stale
                ),
            "Incursion game socket {} is already in use",
            path.display()
        );

        let mut command = crate::tools::studio::companion()?;
        let mut child = command
            .arg("--incursion-companion")
            .arg(&path)
            .arg(data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("starting the Incursion Studio companion")?;
        let output = child
            .stdout
            .take()
            .context("missing Incursion companion output")?;
        let (ready, hello) = mpsc::sync_channel(1);
        let reader = thread::Builder::new()
            .name("incursion-hello".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() {
                    let _ = ready.send(line);
                }
                // Never strand a worker that logs on stdout after the handshake.
                let _ = std::io::copy(&mut reader, &mut std::io::stderr());
            });
        let want = format!(
            "incursion-native-v1 {} {} {} {} {}",
            env!("CARGO_PKG_VERSION"),
            agent_proto::PROTOCOL,
            starter_map::VERSION,
            firefight_kit::KIT_VERSION,
            option_env!("H2_BUILD_SHA").unwrap_or("local")
        );
        if reader.is_err()
            || !hello
                .recv_timeout(Duration::from_secs(10))
                .is_ok_and(|s| s.trim_end() == want)
        {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Incursion needs a matching h2-editor beside h2 or on PATH (expected {want})");
        }
        let (stop, rx) = mpsc::channel();
        let process = OwnedChild(child);
        let worker = thread::Builder::new()
            .name("incursion-companion".into())
            .spawn(move || {
                let result = supervise(process, rx);
                if let Err(e) = &result {
                    eprintln!("play: Incursion Director failed: {e:#}");
                    closer.close();
                }
                result
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }

    pub fn finish(mut self) -> Result<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let _ = self.stop.send(());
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
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn supervise(mut child: OwnedChild, stop: Receiver<()>) -> Result<()> {
    while matches!(
        stop.recv_timeout(Duration::from_millis(100)),
        Err(RecvTimeoutError::Timeout)
    ) {
        if let Some(status) = child.0.try_wait()? {
            ensure!(status.success(), "h2-editor companion exited with {status}");
            return Ok(());
        }
    }
    // Closing our pipe also signals shutdown after an exec or parent crash.
    drop(child.0.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(3);
    while child.0.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            eprintln!("play: stopping the unresponsive Incursion companion");
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}
