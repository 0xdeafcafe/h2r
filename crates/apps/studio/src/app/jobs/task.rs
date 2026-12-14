//! Pipe reads can block. Reader threads send bounded chunks to the editor,
//! which owns the child handle and performs the ordered log writes.
use std::{
    io::{self, BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::log::Log;
use crate::App;

pub(super) trait Job: Send {
    /// None while the job is running. On completion all output is in the log.
    fn poll(&mut self, app: &mut App, log: &mut Log) -> Result<Option<()>, String>;
    /// Request cancellation. Continue polling until all queued output drains.
    fn stop(&mut self) -> Result<(), String>;
}

pub(super) struct StudioJob {
    method: &'static str,
    params: Option<Value>,
}

impl StudioJob {
    pub fn new(method: &'static str, params: Value) -> Self {
        Self {
            method,
            params: Some(params),
        }
    }
}

impl Job for StudioJob {
    fn poll(&mut self, app: &mut App, log: &mut Log) -> Result<Option<()>, String> {
        let Some(params) = self.params.take() else {
            return Ok(Some(()));
        };
        let mut result = crate::api::Api::new()
            .call(app, self.method, params)
            .map_err(|e| e.message)?;
        let mut errors = 0;
        if let Some(Value::Array(findings)) =
            result.as_object_mut().and_then(|o| o.remove("findings"))
        {
            for finding in findings {
                let severity = finding["severity"].as_str().unwrap_or("error");
                if severity == "error" {
                    errors += 1;
                }
                let message = finding["message"].as_str().unwrap_or("");
                let target = finding["target"].as_str().or(finding["file"].as_str());
                let text = match target {
                    Some(target) => format!("{target}: {severity}: {message}"),
                    None => format!("{severity}: {message}"),
                };
                log.line("stdout", text);
            }
        }
        log.line("stdout", result.to_string());
        if errors > 0 || result["ok"] == false {
            return Err(format!(
                "{} reported {} findings of severity error",
                self.method, errors
            ));
        }
        Ok(Some(()))
    }

    fn stop(&mut self) -> Result<(), String> {
        self.params = None;
        Ok(())
    }
}

type Message = io::Result<(&'static str, String)>;

pub(crate) struct ChildJob {
    child: Child,
    label: &'static str,
    rx: Receiver<Message>,
    reaped: bool,
    stopped: Option<Instant>,
    /// Its start is in the log (`started_line`).
    announced: bool,
}

impl ChildJob {
    pub fn spawn(program: &Path, args: &[String], data: &Path) -> Result<Self, String> {
        let mut cmd = Command::new(program);
        cmd.args(args).env("H2_DATA", data);
        Self::spawn_command(cmd, "h2")
    }

    pub(crate) fn spawn_command(mut cmd: Command, label: &'static str) -> Result<Self, String> {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A build owns its linker/workers; Stop applies to all of them.
            cmd.process_group(0);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
        let (tx, rx) = mpsc::sync_channel(256);
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let job = Self {
            child,
            label,
            rx,
            reaped: false,
            stopped: None,
            announced: false,
        };
        reader(out, "stdout", tx.clone())?;
        reader(err, "stderr", tx)?;
        Ok(job)
    }

    fn kill_group(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            // The group leader stays unreaped until both pipes close. Its
            // PID therefore cannot have been reused for another job.
            let result = unsafe { libc::killpg(self.child.id() as libc::pid_t, libc::SIGKILL) };
            if result == -1 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::ESRCH) {
                    return Err(e);
                }
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            self.child.kill()
        }
    }

    /// The log's line for the worker's start, apart from its first output
    /// and its end (`light_bake::Phases`, `light_bake::STARTED`).
    fn started_line(&self) -> String {
        format!("{}{}{}", self.label, crate::app::light_bake::STARTED, self.child.id())
    }

    /// Signal first, then drain readers. They may be blocked on a full
    /// channel. Their EOF and the exit status are consumed on later ticks.
    pub fn signal(&mut self) -> Result<(), String> {
        if !self.reaped {
            self.kill_group()
                .map_err(|e| format!("stopping {}: {e}", self.label))?;
            self.stopped.get_or_insert_with(Instant::now);
        }
        Ok(())
    }
}

fn reader(
    pipe: impl Read + Send + 'static,
    stream: &'static str,
    tx: SyncSender<Message>,
) -> Result<(), String> {
    thread::Builder::new()
        .name(format!("studio-job-{stream}"))
        .spawn(move || {
            let mut input = BufReader::new(pipe);
            // Bound a long line too (a subprocess can emit arbitrary binary).
            let mut bytes = Vec::new();
            loop {
                bytes.clear();
                let message = match (&mut input).take(16 * 1024).read_until(b'\n', &mut bytes) {
                    Ok(0) => break,
                    Ok(_) => {
                        if bytes.last() == Some(&b'\n') {
                            bytes.pop();
                        }
                        if bytes.last() == Some(&b'\r') {
                            bytes.pop();
                        }
                        Ok((stream, String::from_utf8_lossy(&bytes).into_owned()))
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                };
                if tx.send(message).is_err() {
                    break;
                }
            }
        })
        .map(|_| ())
        .map_err(|e| format!("starting {stream} reader: {e}"))
}

impl ChildJob {
    pub(crate) fn drain(
        &mut self,
        mut line: impl FnMut(&'static str, String),
    ) -> Result<Option<()>, String> {
        // Bound the amount of work fed to a single editor frame.
        let mut drained = false;
        for _ in 0..256 {
            match self.rx.try_recv() {
                Ok(Ok((stream, text))) => line(stream, text),
                Ok(Err(e)) => return Err(format!("reading {} output: {e}", self.label)),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    drained = true;
                    break;
                }
            }
        }
        // A detached tool (for example the ADB server) can keep a pipe
        // open after the process group has been stopped. Allow time for
        // buffered output, but never block cancellation on its EOF.
        if !drained
            && !self
                .stopped
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(2))
        {
            return Ok(None);
        }
        let Some(status) = self
            .child
            .try_wait()
            .map_err(|e| format!("waiting for {}: {e}", self.label))?
        else {
            return Ok(None);
        };
        self.reaped = true;
        if status.success() {
            Ok(Some(()))
        } else {
            Err(format!("{} exited with {status}", self.label))
        }
    }
}

impl Job for ChildJob {
    fn poll(&mut self, _app: &mut App, log: &mut Log) -> Result<Option<()>, String> {
        if !std::mem::replace(&mut self.announced, true) {
            log.line("system", self.started_line());
        }
        self.drain(|stream, text| log.line(stream, text))
    }

    fn stop(&mut self) -> Result<(), String> {
        self.signal()
    }
}

impl Drop for ChildJob {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.kill_group();
            let _ = self.child.wait();
        }
    }
}
