//! The `install-content` job: `h2 import`'s installer ([`ark_install::Ark`])
//! over one source of the disc folder, on a worker thread. Its events become
//! log lines and the shared [`Progress`] the source's row on Games draws
//! (docs/apps/studio/design/games.md, "How it works").
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cmd_import::{Event, Installer, Source};

use super::log::Log;
use super::task::Job;
use crate::App;
use crate::app::content_sources::Progress;
use crate::app::games::What;

enum Message {
    Event(Event),
    /// A level starts: how many are done, of how many, which and when.
    Level(u64, u64, String, Instant),
    End(Result<Vec<String>, String>),
}

pub(super) struct InstallJob {
    rx: Receiver<Message>,
    progress: Arc<Mutex<Progress>>,
    cancelled: Arc<AtomicBool>,
}

impl InstallJob {
    pub fn spawn(picked: Source, snapshot: Arc<ark_install::discovery::Snapshot>, data: PathBuf, progress: Arc<Mutex<Progress>>, what: What) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&cancelled);
        std::thread::Builder::new()
            .name("studio-install".into())
            .spawn(move || {
                let events = tx.clone();
                let r = catch_unwind(AssertUnwindSafe(|| {
                    let kind = picked.kind;
                    let mut ark = ark_install::Ark::for_source(snapshot, data, &picked)?;
                    (ark.force, ark.only) = (what.again, what.levels);
                    let starts = Mutex::new(events.clone());
                    ark.told = ark_install::Told::new(move |done, total, level| {
                        let at = Message::Level(done as u64, total as u64, level.to_owned(), Instant::now());
                        let _ = starts.lock().unwrap_or_else(|e| e.into_inner()).send(at);
                    }).until(move || cancel.load(Ordering::Relaxed));
                    ark.install(&[kind], &mut |e| {
                        let _ = events.send(Message::Event(e));
                    })
                }))
                .unwrap_or_else(|_| Err("the installer stopped (a panic; see the log)".into()));
                let _ = tx.send(Message::End(r));
                crate::api::server::wake();
            })
            .map_err(|e| format!("starting the install: {e}"))?;
        Ok(Self { rx, progress, cancelled })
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
                Message::Level(done, total, level, at) => {
                    let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
                    (p.done, p.total) = (done, total);
                    p.starts.push((level, at));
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
        self.cancelled.store(true, Ordering::Relaxed);
        self.progress.lock().unwrap_or_else(|e| e.into_inner()).cancelled = true;
        Ok(())
    }
}
