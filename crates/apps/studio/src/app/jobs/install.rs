//! The `install-content` job: `h2 import`'s installer ([`ark_install::Ark`])
//! over one source of the disc folder, on a worker thread. Its events become
//! log lines and the shared [`Progress`] the source's Home row draws
//! (docs/apps/studio/home.md, "Install").
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use cmd_import::{Event, Installer, Source};

use super::log::Log;
use super::task::Job;
use crate::App;
use crate::app::content_sources::Progress;

enum Message {
    Event(Event),
    End(Result<Vec<String>, String>),
}

pub(super) struct InstallJob {
    rx: Receiver<Message>,
    progress: Arc<Mutex<Progress>>,
}

impl InstallJob {
    pub fn spawn(picked: Source, snapshot: Arc<ark_install::discovery::Snapshot>, data: PathBuf, progress: Arc<Mutex<Progress>>, force: bool) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("studio-install".into())
            .spawn(move || {
                let events = tx.clone();
                let r = catch_unwind(AssertUnwindSafe(|| {
                    let kind = picked.kind;
                    let mut ark = ark_install::Ark::for_source(snapshot, data, &picked)?;
                    ark.force = force;
                    ark.install(&[kind], &mut |e| {
                        let _ = events.send(Message::Event(e));
                    })
                }))
                .unwrap_or_else(|_| Err("the installer stopped (a panic; see the log)".into()));
                let _ = tx.send(Message::End(r));
            })
            .map_err(|e| format!("starting the install: {e}"))?;
        Ok(Self { rx, progress })
    }

    fn finish(&self, r: Result<Vec<String>, String>) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        p.finished = Some(r);
    }
}

impl Job for InstallJob {
    fn poll(&mut self, _app: &mut App, log: &mut Log) -> Result<Option<()>, String> {
        // Bound the work fed to one editor frame.
        for _ in 0..256 {
            let message = match self.rx.try_recv() {
                Ok(m) => m,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => {
                    let why = "the install ended without a result".to_owned();
                    self.finish(Err(why.clone()));
                    return Err(why);
                }
            };
            match message {
                Message::Event(Event::Log(line)) => {
                    self.progress.lock().unwrap_or_else(|e| e.into_inner()).line = line.clone();
                    log.line("stdout", line);
                }
                Message::Event(Event::Progress(_, done, total)) => {
                    let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
                    p.done = done;
                    p.total = total;
                }
                Message::Event(Event::Start(k)) => log.line("system", format!("{}: installing", k.label())),
                Message::Event(Event::Done(k)) => log.line("system", format!("{}: done", k.label())),
                Message::End(Ok(lines)) => {
                    for l in &lines {
                        log.line("stdout", l.clone());
                    }
                    self.finish(Ok(lines));
                    return Ok(Some(()));
                }
                Message::End(Err(e)) => {
                    self.finish(Err(e.clone()));
                    return Err(e);
                }
            }
        }
        Ok(None)
    }

    fn stop(&mut self) -> Result<(), String> {
        Err("an install runs to its end; it cannot stop part way".into())
    }
}
