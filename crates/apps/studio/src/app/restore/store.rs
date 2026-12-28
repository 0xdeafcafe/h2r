use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use serde_json::Value;

use super::{SESSION, SESSION_LAST_GOOD};
use crate::restart_record;

pub(super) fn decode(bytes: &[u8]) -> Result<Value, String> {
    let value = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
    restart_record::open(value)
}

fn write(path: &Path, snapshot: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(&restart_record::seal(snapshot)).map_err(io::Error::other)?;
    content::store::write_atomic(path, &bytes)
}

fn save_session(dir: &Path, snapshot: &Value) -> io::Result<()> {
    let current = dir.join(SESSION);
    if let Ok(old) = std::fs::read(&current)
        && decode(&old).is_ok()
    {
        content::store::write_atomic(&dir.join(SESSION_LAST_GOOD), &old)?;
    }
    write(&current, snapshot)
}

/// Only the worker encodes and writes the record. One checkpoint may be
/// outstanding beside the final write, and the final acknowledgement gates exit.
pub struct RestartWriter {
    send: Sender<Write>,
    done: Receiver<Written>,
}

struct Write {
    session: Option<PathBuf>,
    handoff: Option<PathBuf>,
    snapshot: Value,
    final_write: bool,
}

pub struct Written {
    pub final_write: bool,
    pub result: Result<(), String>,
}

impl RestartWriter {
    pub fn spawn() -> io::Result<Self> {
        let (send, work) = mpsc::channel::<Write>();
        let (finish, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("ick-session".into())
            .spawn(move || {
                while let Ok(Write {
                    session,
                    handoff,
                    snapshot,
                    final_write,
                }) = work.recv()
                {
                    let result = (|| {
                        if let Some(dir) = session {
                            save_session(&dir, &snapshot)?;
                        }
                        if let Some(path) = handoff {
                            write(&path, &snapshot)?;
                        }
                        Ok::<_, io::Error>(())
                    })()
                    .map_err(|why| why.to_string());
                    if finish
                        .send(Written {
                            final_write,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    crate::api::server::wake();
                }
            })?;
        Ok(Self { send, done })
    }

    pub fn queue(
        &self,
        session: Option<PathBuf>,
        handoff: Option<PathBuf>,
        snapshot: Value,
        final_write: bool,
    ) -> Result<(), String> {
        self.send
            .send(Write {
                session,
                handoff,
                snapshot,
                final_write,
            })
            .map_err(|_| "the session writer stopped".into())
    }

    pub fn written(&self) -> Result<Option<Written>, String> {
        match self.done.try_recv() {
            Ok(done) => Ok(Some(done)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("the session writer stopped".into()),
        }
    }
}
