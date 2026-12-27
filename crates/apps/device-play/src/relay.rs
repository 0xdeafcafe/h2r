//! The agent API of the game on a device, as a socket on this computer. It
//! is there while the device's game is followed, only this person opens it,
//! and what connects to it talks to that game as to one that runs here:
//! `h2 agent`, the editor's pairing, a test.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use agent_proto::discover;
use agent_proto::local_socket::{UnixStream, listen};

use crate::build::key;
use crate::talk::Way;

pub struct Relay {
    path: PathBuf,
    ends: Arc<AtomicBool>,
}

/// The name of the socket for the device `id`: short, for a socket's path
/// has room for 103 bytes.
fn file(id: &str) -> String {
    format!("device-{}.sock", &key([id])[..10])
}

impl Relay {
    /// Opens it where a game that runs here opens its own.
    pub fn open(id: &str, way: Way) -> io::Result<Self> {
        Self::open_in(&discover::dir(), id, way)
    }

    pub fn open_in(dir: &Path, id: &str, way: Way) -> io::Result<Self> {
        discover::create_private_dir(dir)?;
        let path = dir.join(file(id));
        let listener = listen(&path)?;
        let ends = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&ends);
        thread::Builder::new()
            .name("device-relay".into())
            .spawn(move || {
                for came in listener.incoming() {
                    if ended.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(here) = came else { continue };
                    let way = way.clone();
                    let _ =
                        thread::Builder::new()
                            .name("device-relay-in".into())
                            .spawn(move || {
                                if let Err(e) = carry(here, &way) {
                                    eprintln!("devices: {e}");
                                }
                            });
                }
            })?;
        Ok(Self { path, ends })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        // The listener hears of it by a connection.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One connection here is one there, until either ends.
fn carry(here: UnixStream, way: &Way) -> Result<(), String> {
    let shut = |e: String| {
        let _ = here.shutdown(Shutdown::Both);
        e
    };
    let client = way.connect().map_err(|e| shut(e.1))?;
    let (mut reads, mut writes, ends) = client.agent().map_err(|e| shut(format!("{e:#}")))?;
    let mut from = here.try_clone().map_err(|e| e.to_string())?;
    let out = thread::Builder::new()
        .name("device-relay-out".into())
        .spawn(move || {
            let _ = pass(&mut from, &mut writes);
            writes.close();
            ends.end();
        })
        .map_err(|e| e.to_string())?;
    let mut to = here;
    let _ = pass(&mut reads, &mut to);
    let _ = to.shutdown(Shutdown::Both);
    let _ = out.join();
    Ok(())
}

/// Copies what comes at once: `io::copy` would keep a line back.
fn pass(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut bytes = vec![0; 1 << 16];
    loop {
        let n = match from.read(&mut bytes) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&bytes[..n])?;
        to.flush()?;
    }
}
