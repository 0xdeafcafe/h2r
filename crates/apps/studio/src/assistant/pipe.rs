//! The process a conversation talks to: lines in, lines out, and how it is
//! stopped. Tests put a list of lines in its place ([`Starter`]).

use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use host_shell::process::Tree;

/// How long a program has to end once its input is closed.
const GRACE: Duration = Duration::from_secs(3);
/// What is kept of what it said on stderr, to say why it ended.
const SAID: usize = 2000;

/// A program to run.
#[derive(Clone, PartialEq, Eq)]
pub struct Start {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

/// Without the values of its variables: one can be a key.
impl fmt::Debug for Start {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env: Vec<&str> = self.env.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Start").field("program", &self.program).field("args", &self.args).field("env", &env).field("cwd", &self.cwd).finish()
    }
}

/// What came from a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    Line(String),
    /// It ended, with the last it said on stderr.
    End(String),
}

pub trait Pipe: Send {
    fn write(&mut self, line: &str) -> Result<(), String>;
    /// What has come and was not read yet.
    fn read(&mut self) -> Option<Came>;
    /// Ctrl-C.
    fn interrupt(&mut self);
}

/// Runs a program. The panel's is [`system`].
pub type Starter = Arc<dyn Fn(&Start) -> Result<Box<dyn Pipe>, String> + Send + Sync>;

/// Runs it for real.
pub fn system() -> Starter {
    Arc::new(|start: &Start| Ok(Box::new(Process::start(start)?) as Box<dyn Pipe>))
}

struct Process {
    child: Option<(Child, Tree)>,
    stdin: Option<ChildStdin>,
    came: Receiver<Came>,
    ended: bool,
}

impl Process {
    fn start(start: &Start) -> Result<Self, String> {
        std::fs::create_dir_all(&start.cwd).map_err(|e| format!("{}: {e}", start.cwd.display()))?;
        let mut cmd = Command::new(&start.program);
        // A Studio an agent started has its variables: they are not the owner's.
        for name in crate::app::rush_session::inherited_agent_env() {
            cmd.env_remove(name);
        }
        cmd.args(&start.args)
            .envs(start.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&start.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own group: Ctrl-C in Studio's terminal is Studio's.
        let (mut child, tree) = Tree::spawn(&mut cmd).map_err(|e| format!("{}: {e}", start.program.display()))?;
        let (tx, came) = mpsc::channel();
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let said = std::thread::spawn(move || {
            let mut said = String::new();
            let mut private = false;
            for line in BufReader::new(stderr?).lines().map_while(Result::ok) {
                // This text can become a saved note. A sign-in link may
                // continue on the next line, so drain the remaining output.
                private = private || super::connect::sign_in_error(&line);
                if private {
                    continue;
                }
                said.push_str(&line);
                said.push('\n');
                if said.len() > 2 * SAID {
                    said = tail(&said).to_owned();
                }
            }
            Some(if private { "Check your Assistant connection".to_owned() } else { said })
        });
        if let Some(stdout) = stdout {
            std::thread::Builder::new()
                .name("assistant-read".into())
                .spawn(move || {
                    read(stdout, &tx);
                    let said = said.join().ok().flatten().unwrap_or_default();
                    let _ = tx.send(Came::End(tail(said.trim()).to_owned()));
                    wake();
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Self { child: Some((child, tree)), stdin, came, ended: false })
    }
}

/// The last [`SAID`] bytes of `text` or so, from the start of a character.
pub(super) fn tail(text: &str) -> &str {
    let mut from = text.len().saturating_sub(SAID);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

fn read(out: impl std::io::Read, tx: &Sender<Came>) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    loop {
        line.clear();
        match out.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {
                let line = String::from_utf8_lossy(&line).trim().to_owned();
                if !line.is_empty() && tx.send(Came::Line(line)).is_err() {
                    return;
                }
                wake();
            }
            _ => return,
        }
    }
}

/// The window sleeps between frames: what came is drawn at once.
fn wake() {
    #[cfg(any(unix, windows))]
    crate::api::server::wake();
}

impl Pipe for Process {
    fn write(&mut self, line: &str) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("The program has ended")?;
        writeln!(stdin, "{line}").and_then(|()| stdin.flush()).map_err(|e| format!("The program takes no more: {e}"))
    }

    fn read(&mut self) -> Option<Came> {
        let came = self.came.try_recv().ok();
        self.ended |= matches!(came, Some(Came::End(_)));
        came
    }

    fn interrupt(&mut self) {
        #[cfg(unix)]
        if let Some((child, _)) = self.child.as_ref().filter(|_| !self.ended) {
            // SAFETY: the child has not been waited for, so the id is its own.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
        }
        #[cfg(not(unix))]
        if let Some((child, tree)) = self.child.as_mut() {
            let _ = tree.kill(child);
        }
    }
}

impl Drop for Process {
    /// Closing its input asks it to end. One that does not is killed, off
    /// the window's thread.
    fn drop(&mut self) {
        self.stdin = None;
        let Some((mut child, tree)) = self.child.take() else { return };
        std::thread::spawn(move || {
            let until = Instant::now() + GRACE;
            while Instant::now() < until {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = tree.kill(&mut child);
            let _ = child.wait();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_last_word_is_cut_between_characters() {
        let long = "é".repeat(SAID);
        assert!(tail(&long).len() <= SAID && tail(&long).starts_with('é'));
        assert_eq!(tail("short"), "short");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_answers_line_by_line_and_says_why_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let start = Start {
            program: "/bin/sh".into(),
            args: ["-c", "read line; echo \"got $line $WORD\"; echo why >&2; exit 3"].map(str::to_owned).into(),
            env: vec![("WORD".into(), "here".into())],
            cwd: dir.path().join("new"),
        };
        let mut pipe = system()(&start).unwrap();
        pipe.write("hello").unwrap();
        let mut came = Vec::new();
        let until = Instant::now() + Duration::from_secs(10);
        while came.len() < 2 && Instant::now() < until {
            came.extend(pipe.read());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(came, [Came::Line("got hello here".into()), Came::End("why".into())]);
    }
}
