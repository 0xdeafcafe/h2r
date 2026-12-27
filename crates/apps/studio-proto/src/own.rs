//! A Studio with no window that another program starts for itself, and that
//! ends with it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use agent_proto::{Client, Endpoint};

/// How long it may take to answer for the first time: it opens a disc and a
/// level first.
const START: Duration = Duration::from_secs(120);
/// How long it has to leave.
const LEAVE: Duration = Duration::from_secs(5);

/// A Studio of its own. It ends when this is let go.
pub struct Own {
    child: Child,
    socket: PathBuf,
}

/// A connection to the Studio that listens on `path`.
pub fn connect(path: &Path) -> std::io::Result<Client> {
    Client::connect_to(&Endpoint::Unix(path.to_path_buf()))
}

impl Own {
    /// Starts this very program again, as a Studio with no window and `args`.
    pub fn start(args: &[OsString]) -> Result<Self, String> {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let failed = |e: std::io::Error| format!("A Studio with no window was not started: {e}");
        let exe = std::env::current_exe().map_err(failed)?;
        let started = STARTED.fetch_add(1, Ordering::Relaxed);
        let socket = std::env::temp_dir().join(format!("h2studio-mcp-{}-{started}.sock", std::process::id()));
        let child = Command::new(exe)
            .args(["--serve", "--with-stdin", "--socket"])
            .arg(&socket)
            .args(args)
            // It ends when this pipe does, however this program ends.
            .stdin(Stdio::piped())
            // Stdout is the client's.
            .stdout(Stdio::null())
            .spawn()
            .map_err(failed)?;
        Ok(Own { child, socket })
    }

    /// Its first connection, once it listens.
    pub fn first(&mut self) -> Result<Client, String> {
        let until = Instant::now() + START;
        loop {
            if let Ok(client) = self.connect() {
                return Ok(client);
            }
            if let Some(status) = self.ended() {
                return Err(format!("A Studio with no window did not start ({status})."));
            }
            if Instant::now() > until {
                return Err("A Studio with no window did not answer within two minutes.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn connect(&self) -> std::io::Result<Client> {
        connect(&self.socket)
    }

    /// How it ended, once it has.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let until = Instant::now() + LEAVE;
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }
}
