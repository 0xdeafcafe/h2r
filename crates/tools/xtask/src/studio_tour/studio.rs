use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::Options;

const LOOK_EVERY: Duration = Duration::from_millis(50);
const START_LIMIT: Duration = Duration::from_secs(60);
const CALL_LIMIT: Duration = Duration::from_secs(120);
const STOP_LIMIT: Duration = Duration::from_secs(4);

/// Wait for a child we own and reap it. A Studio gets the open stdin pipe
/// for its lifetime, so it also shuts down if xtask is interrupted.
struct OwnedChild(Child);

impl OwnedChild {
    fn wait_for(&mut self, time: Duration) -> std::io::Result<Option<ExitStatus>> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(Some(status));
            }
            if start.elapsed() >= time {
                return Ok(None);
            }
            thread::sleep(LOOK_EVERY);
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        let was_server = self.0.stdin.take().is_some();
        let grace = if was_server {
            STOP_LIMIT
        } else {
            Duration::ZERO
        };
        if !matches!(self.wait_for(grace), Ok(Some(_))) {
            // Child::kill targets this child only, even when several Studios
            // and the owner's window have the same executable name.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) struct Studio {
    // Drop the child before removing its private data and socket directory.
    child: OwnedChild,
    scratch: tempfile::TempDir,
    socket: PathBuf,
    program: PathBuf,
}

pub(super) struct CallError {
    pub message: String,
    pub rpc: Option<Value>,
}

impl Studio {
    pub fn start(options: &Options, out: &Path, worker: usize, theme: &str) -> Result<Self> {
        let temp = super::outside_git(&std::env::temp_dir())?;
        let scratch = tempfile::Builder::new().prefix("st").tempdir_in(temp)?;
        let data = scratch.path().join("d");
        let cache = scratch.path().join("c");
        let socket = scratch.path().join("s");
        fs::create_dir(&data)?;
        fs::create_dir(&cache)?;
        let log_path = out.join(format!("studio-{worker}.log"));
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        writeln!(
            log,
            "\nStarting Studio for {theme} with socket {}",
            socket.display()
        )?;
        let child = Command::new(&options.studio)
            .args([
                "--serve",
                "--isolated",
                "--with-stdin",
                "--no-disc",
                "--socket",
            ])
            .arg(&socket)
            .arg("--data")
            .arg(&data)
            .env("H2_DATA", &data)
            .env("H2_CONFIG_ROOT", &data)
            .env("H2_CACHE_ROOT", &cache)
            .env("H2_CODEX", scratch.path().join("no-codex"))
            .env("TMPDIR", scratch.path())
            .env("TMP", scratch.path())
            .env("TEMP", scratch.path())
            .env_remove("H2_STUDIO_AGENT")
            .env_remove("H2_STUDIO")
            .env_remove("H2_AGENT")
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("starting {}", options.studio.display()))?;
        let mut studio = Self {
            child: OwnedChild(child),
            scratch,
            socket,
            program: options.studio.clone(),
        };
        studio
            .ready()
            .with_context(|| format!("Studio worker {worker} (see {})", log_path.display()))?;

        let disc = options
            .disc
            .to_str()
            .context("Studio needs a UTF-8 disc path")?;
        let source = studio
            .call("source.open", json!({"path": disc}))
            .map_err(|error| anyhow::anyhow!("source.open: {}", error.message))?;
        ensure!(
            source["maps"]
                .as_array()
                .is_some_and(|maps| !maps.is_empty()),
            "no levels found on {}",
            options.disc.display()
        );
        Ok(studio)
    }

    fn ready(&mut self) -> Result<()> {
        let start = Instant::now();
        while !self.socket.exists() {
            if let Some(status) = self.child.0.try_wait()? {
                bail!("Studio exited before opening its socket ({status})");
            }
            ensure!(
                start.elapsed() < START_LIMIT,
                "Studio did not open its socket in {START_LIMIT:?}"
            );
            thread::sleep(LOOK_EVERY);
        }
        let status = self
            .call("session.status", json!({}))
            .map_err(|error| anyhow::anyhow!("session.status: {}", error.message))?;
        ensure!(status["window"] == false, "Studio is not headless");
        Ok(())
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, CallError> {
        self.run_call(method, params).unwrap_or_else(|err| {
            Err(CallError {
                message: format!("{err:#}"),
                rpc: None,
            })
        })
    }

    /// Use the built binary's client so framing, socket selection and RPC
    /// decoding match Studio, including on hosts with different sockets.
    fn run_call(&self, method: &str, params: Value) -> Result<Result<Value, CallError>> {
        let mut stdout = tempfile::tempfile_in(self.scratch.path())?;
        let mut stderr = tempfile::tempfile_in(self.scratch.path())?;
        let child = Command::new(&self.program)
            .args(["call", "--socket"])
            .arg(&self.socket)
            .args(["--timeout", "110", method])
            .arg(params.to_string())
            .env_remove("H2_STUDIO_AGENT")
            .env_remove("H2_STUDIO")
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()
            .with_context(|| format!("starting client for {method}"))?;
        let mut client = OwnedChild(child);
        let status = client
            .wait_for(CALL_LIMIT)?
            .with_context(|| format!("{method} did not answer in {CALL_LIMIT:?}"))?;
        if status.success() {
            stdout.rewind()?;
            return Ok(Ok(
                serde_json::from_reader(stdout).with_context(|| format!("decoding {method}"))?
            ));
        }
        let detail = read_text(&mut stderr)?;
        // The client may put progress lines before the indented RPC error.
        let rpc = detail
            .match_indices('{')
            .find_map(|(at, _)| serde_json::from_str::<Value>(&detail[at..]).ok());
        let message = rpc
            .as_ref()
            .and_then(|v| v["message"].as_str())
            .unwrap_or(detail.trim());
        let message = if message.is_empty() {
            status.to_string()
        } else {
            message.to_owned()
        };
        Ok(Err(CallError { message, rpc }))
    }
}

fn read_text(file: &mut File) -> std::io::Result<String> {
    file.rewind()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
