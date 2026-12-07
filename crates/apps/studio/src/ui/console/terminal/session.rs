use super::super::completion::{self, Completion};
use super::backend::{self, TerminalBackend};
use super::streams;
use super::Program;
use crate::app::App;
use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, SyncSender},
};
use std::thread;

pub(super) struct Session {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    size: PtySize,
    /// The shell's `h2` completion; none for a [`Program::Command`].
    completion: Option<Completion>,
    _stop_io: streams::Stop,
    errors: Receiver<std::io::Error>,
    pub(super) exit: Option<ExitStatus>,
    pub(super) screen: Arc<Mutex<Box<dyn TerminalBackend>>>,
    pub(super) input: SyncSender<Vec<u8>>,
}

impl Session {
    pub(super) fn open(size: PtySize, app: &App, program: &Program) -> Result<Self> {
        let pair = native_pty_system().openpty(size).context("open PTY")?;
        let (cmd, shell, completion) = match program {
            Program::Shell => {
                let shell = PathBuf::from(CommandBuilder::new_default_prog().get_shell());
                let mut cmd = CommandBuilder::new(&shell);
                cmd.env("H2_DATA", app.data_root());
                cmd.env("TERM", "xterm-256color");
                cmd.env("COLORTERM", "truecolor");
                cmd.cwd(std::env::current_dir()?);
                let completion = completion::configure(&mut cmd, &shell, app)?;
                (cmd, shell, Some(completion))
            }
            Program::Command { program, args, env, cwd } => {
                let mut cmd = CommandBuilder::new(program);
                cmd.args(args);
                for k in crate::app::chat_session::inherited_agent_env() {
                    cmd.env_remove(k);
                }
                cmd.env("TERM", "xterm-256color");
                cmd.env("COLORTERM", "truecolor");
                for (k, v) in env {
                    cmd.env(k, v);
                }
                cmd.cwd(cwd);
                (cmd, program.clone(), None)
            }
        };
        let streams::Streams {
            mut reader,
            mut writer,
            stop,
        } = streams::open(&*pair.master)?;
        // Keyboard writes (especially a paste to a stopped process) never block a UI frame.
        let (input, keyboard) = mpsc::sync_channel::<Vec<u8>>(128);
        let (errors, received) = mpsc::channel();
        let screen = backend::open(size.rows, size.cols, input.clone());
        let child = pair
            .slave
            .spawn_command(cmd)
            .with_context(|| shell.display().to_string())?;
        drop(pair.slave);
        let session = Self {
            master: pair.master,
            child,
            size,
            completion,
            _stop_io: stop,
            screen: Arc::new(Mutex::new(screen)),
            input,
            errors: received,
            exit: None,
        };
        let writer_errors = errors.clone();
        thread::Builder::new()
            .name("studio-shell-input".into())
            .spawn(move || {
                for bytes in keyboard {
                    if let Err(e) = writer.write_all(&bytes) {
                        let _ = writer_errors.send(e);
                        break;
                    }
                }
            })?;
        let screen = session.screen.clone();
        thread::Builder::new()
            .name("studio-shell-output".into())
            .spawn(move || {
                let mut buf = [0; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => screen.lock().unwrap().feed(&buf[..n]),
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => {
                            let _ = errors.send(e);
                            break;
                        }
                    }
                }
            })?;
        Ok(session)
    }

    pub(super) fn update(&mut self, size: PtySize, app: &App) -> Result<()> {
        if self.exit.is_none() {
            self.exit = self.child.try_wait()?;
        }
        if self.exit.is_some() {
            return Ok(());
        }
        if let Ok(error) = self.errors.try_recv() {
            return Err(error.into());
        }
        if let Some(completion) = &mut self.completion {
            completion.refresh(app)?;
        }
        if self.size != size {
            let mut screen = self.screen.lock().unwrap();
            self.master.resize(size)?;
            if (size.rows, size.cols) != (self.size.rows, self.size.cols) {
                screen.resize(size.rows, size.cols);
            }
            self.size = size;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.exit.is_none() && !matches!(self.child.try_wait(), Ok(Some(_))) {
            // A running foreground command occupies its own process group.
            #[cfg(unix)]
            if let Some(group) = self.master.process_group_leader() {
                // SAFETY: tcgetpgrp returned this PTY's positive foreground pgid.
                unsafe { libc::kill(-group, libc::SIGHUP) };
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
