//! The programs of others that do the work: Cargo, Xcode, Android's tools.
//! Everything goes through [`Tools`], so that a test stands in for them.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use host_shell::process::Tree;

/// Lines of a tool's own words that are kept for the person.
const KEPT: usize = 80;

/// Ends what it was given to, from another thread.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// One start of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
    pub unset: Vec<String>,
    pub dir: Option<PathBuf>,
    pub input: Vec<u8>,
}

impl Call {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_owned(),
            ..Self::default()
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args(mut self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Self {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }

    pub fn env(mut self, key: &str, value: impl AsRef<OsStr>) -> Self {
        self.env.push((key.to_owned(), value.as_ref().to_owned()));
        self
    }

    pub fn unset(mut self, key: &str) -> Self {
        self.unset.push(key.to_owned());
        self
    }

    pub fn dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.dir = Some(dir.as_ref().to_owned());
        self
    }

    pub fn input(mut self, bytes: &[u8]) -> Self {
        self.input = bytes.to_owned();
        self
    }

    /// The program and its arguments, for a test and for Details.
    pub fn words(&self) -> String {
        let name = Path::new(&self.program)
            .file_name()
            .unwrap_or(&self.program);
        std::iter::once(name)
            .chain(self.args.iter().map(OsString::as_os_str))
            .map(OsStr::to_string_lossy)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The person stopped it.
    Stopped,
    /// The program is not on this computer.
    Missing(String),
    /// It ended badly. These are its last words.
    Said(String),
}

impl Fail {
    pub fn said(&self) -> String {
        match self {
            Self::Stopped => "stopped".to_owned(),
            Self::Missing(program) => format!("{program}: program not found"),
            Self::Said(said) => said.clone(),
        }
    }
}

/// What a program that is talked to is told.
pub enum Answer {
    Nothing,
    /// These bytes, on its standard input.
    Says(Vec<u8>),
    /// It is ended, as [`Stop`] ends it.
    Ends,
}

pub trait Tools: Send + Sync {
    /// Runs `call` to its end and answers what it wrote on its standard
    /// output. `each` hears every line of both outputs as it comes.
    fn run(&self, call: &Call, stop: &Stop, each: &mut dyn FnMut(&str)) -> Result<Vec<u8>, Fail>;

    /// Runs `call`, which asks for something on the way. `hears` is given
    /// what it writes as it comes, a question with no line's end too, and
    /// nothing at least ten times a second; it says what is answered. What is
    /// answered is in no words of a failure unless the program repeats it.
    fn talk(&self, call: &Call, stop: &Stop, hears: &mut dyn FnMut(&str) -> Answer) -> Result<(), Fail>;

    /// Where a program is, for what only wants to know.
    fn find(&self, program: &str) -> Option<PathBuf>;

    /// Shows a page or opens a file as a double click does.
    fn open(&self, what: &str) -> Result<(), String>;
}

/// This computer's own programs.
#[derive(Clone, Debug)]
pub struct Real {
    /// A window opened from the desktop has no shell's `PATH`: these places
    /// are looked in after it.
    dirs: Vec<PathBuf>,
}

impl Default for Real {
    fn default() -> Self {
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .collect();
        if let Some(home) = std::env::home_dir() {
            dirs.push(home.join(".cargo/bin"));
        }
        if cfg!(unix) {
            dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        }
        Self { dirs }
    }
}

impl Real {
    fn start(&self, call: &Call, input: Stdio) -> Result<(Child, Tree), Fail> {
        let name = call.program.to_string_lossy().into_owned();
        let program = if Path::new(&call.program).components().count() > 1 {
            PathBuf::from(&call.program)
        } else {
            self.find(&name).ok_or(Fail::Missing(name.clone()))?
        };
        let mut command = Command::new(&program);
        command.args(&call.args);
        if let Ok(path) = std::env::join_paths(&self.dirs) {
            command.env("PATH", path);
        }
        for key in &call.unset {
            command.env_remove(key);
        }
        command.envs(call.env.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = &call.dir {
            command.current_dir(dir);
        }
        command
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Tree::spawn(&mut command).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Fail::Missing(name.clone())
            } else {
                Fail::Said(format!("{name}: {e}"))
            }
        })
    }
}

impl Tools for Real {
    fn run(&self, call: &Call, stop: &Stop, each: &mut dyn FnMut(&str)) -> Result<Vec<u8>, Fail> {
        let name = call.program.to_string_lossy().into_owned();
        let input = if call.input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        };
        let (mut child, tree) = self.start(call, input)?;
        if let Some(mut to) = child.stdin.take() {
            let bytes = call.input.clone();
            thread::spawn(move || {
                let _ = to.write_all(&bytes);
            });
        }
        let (tell, told) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            follow(out, true, tell.clone());
        }
        if let Some(err) = child.stderr.take() {
            follow(err, false, tell);
        }
        let mut wrote = Vec::new();
        let mut last = VecDeque::new();
        loop {
            match told.recv_timeout(Duration::from_millis(100)) {
                Ok((out, line)) => {
                    let text = String::from_utf8_lossy(&line);
                    let text = text.trim_end();
                    if !text.is_empty() {
                        each(text);
                        if last.len() == KEPT {
                            last.pop_front();
                        }
                        last.push_back(text.to_owned());
                    }
                    if out {
                        wrote.extend_from_slice(&line);
                    }
                }
                // Both outputs are closed, so it has ended or is about to.
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if stop.stopped() {
                let _ = tree.kill(&mut child);
                let _ = child.wait();
                return Err(Fail::Stopped);
            }
        }
        let status = child
            .wait()
            .map_err(|e| Fail::Said(format!("{name}: {e}")))?;
        if status.success() {
            return Ok(wrote);
        }
        last.push_back(format!("{name} ended with {status}"));
        Err(Fail::Said(last.into_iter().collect::<Vec<_>>().join("\n")))
    }

    fn talk(&self, call: &Call, stop: &Stop, hears: &mut dyn FnMut(&str) -> Answer) -> Result<(), Fail> {
        let name = call.program.to_string_lossy().into_owned();
        let (mut child, tree) = self.start(call, Stdio::piped())?;
        // It is open for as long as the program runs: its end is an answer too.
        let mut to = child.stdin.take();
        let (tell, told) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            pieces(out, tell.clone());
        }
        if let Some(err) = child.stderr.take() {
            pieces(err, tell);
        }
        let mut last = String::new();
        loop {
            let piece = match told.recv_timeout(Duration::from_millis(100)) {
                Ok(piece) => String::from_utf8_lossy(&piece).into_owned(),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => String::new(),
            };
            last.push_str(&piece);
            let ends = match hears(&piece) {
                Answer::Nothing => false,
                Answer::Ends => true,
                Answer::Says(bytes) => {
                    // One that ended meanwhile says why itself.
                    if let Some(to) = &mut to {
                        let _ = to.write_all(&bytes).and_then(|()| to.flush());
                    }
                    false
                }
            };
            if ends || stop.stopped() {
                let _ = tree.kill(&mut child);
                let _ = child.wait();
                return Err(Fail::Stopped);
            }
        }
        let status = child
            .wait()
            .map_err(|e| Fail::Said(format!("{name}: {e}")))?;
        if status.success() {
            return Ok(());
        }
        let lines: Vec<&str> = last.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
        let kept = lines[lines.len().saturating_sub(KEPT)..].join("\n");
        Err(Fail::Said(format!("{kept}\n{name} ended with {status}")))
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        host_shell::program::find(program, &self.dirs, Path::is_file)
    }

    fn open(&self, what: &str) -> Result<(), String> {
        if what.starts_with("x-apple.systempreferences:") {
            host_shell::files::open_settings(what)
        } else if what.contains("://") {
            host_shell::files::open_link(what)
        } else {
            host_shell::files::open(Path::new(what))
        }
    }
}

/// Each line of `from`, with whether it is the standard output's. A line of a
/// binary answer is as long as it is.
fn follow(from: impl Read + Send + 'static, out: bool, tell: mpsc::Sender<(bool, Vec<u8>)>) {
    thread::spawn(move || {
        let mut from = BufReader::new(from);
        loop {
            let mut line = Vec::new();
            match from.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    if tell.send((out, line)).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

/// What `from` has as it comes, whether a line is whole or not.
fn pieces(mut from: impl Read + Send + 'static, tell: mpsc::Sender<Vec<u8>>) {
    thread::spawn(move || {
        let mut piece = [0; 4096];
        loop {
            match from.read(&mut piece) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    if tell.send(piece[..n].to_vec()).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

/// Tools that answer what a test says, and keep what they were asked.
#[cfg(test)]
pub mod acted {
    use std::sync::Mutex;

    use super::*;

    type Acts = Box<dyn Fn(&Call) -> Option<Result<Vec<u8>, Fail>> + Send + Sync>;

    /// A turn of a program that asks.
    #[derive(Clone, Debug)]
    pub enum Turn {
        Says(&'static str),
        /// It goes on only when it is answered exactly this.
        Hears(&'static str),
        /// It never says another word.
        Hangs,
        Fails(&'static str),
    }

    #[derive(Default)]
    pub struct Acted {
        pub calls: Mutex<Vec<String>>,
        answers: Vec<Acts>,
        talks: Vec<Vec<Turn>>,
        turns: Mutex<usize>,
        talked: Arc<AtomicBool>,
        talking: Mutex<usize>,
    }

    impl Acted {
        /// Any call whose words hold `words` answers `said`.
        pub fn says(self, words: &'static str, said: impl Into<Vec<u8>>) -> Self {
            let said = said.into();
            self.does(move |call| call.words().contains(words).then(|| Ok(said.clone())))
        }

        pub fn fails(self, words: &'static str, said: &'static str) -> Self {
            self.does(move |call| {
                call.words()
                    .contains(words)
                    .then(|| Err(Fail::Said(said.to_owned())))
            })
        }

        pub fn does(
            mut self,
            answer: impl Fn(&Call) -> Option<Result<Vec<u8>, Fail>> + Send + Sync + 'static,
        ) -> Self {
            self.answers.push(Box::new(answer));
            self
        }

        /// The next program that is talked to goes through `turns`, then ends
        /// well.
        pub fn talks(mut self, turns: impl Into<Vec<Turn>>) -> Self {
            self.talks.push(turns.into());
            self
        }

        /// Sets `flag` once a program was talked to.
        pub fn when_talked(mut self, flag: Arc<AtomicBool>) -> Self {
            self.talked = flag;
            self
        }

        /// How many programs are talked to now.
        pub fn talking(&self) -> usize {
            *self.talking.lock().unwrap()
        }

        pub fn asked(&self, words: &str) -> usize {
            let calls = self.calls.lock().unwrap();
            calls.iter().filter(|c| c.contains(words)).count()
        }
    }

    impl Tools for Acted {
        fn run(&self, call: &Call, stop: &Stop, _: &mut dyn FnMut(&str)) -> Result<Vec<u8>, Fail> {
            self.calls.lock().unwrap().push(call.words());
            if stop.stopped() {
                return Err(Fail::Stopped);
            }
            self.answers
                .iter()
                .find_map(|answer| answer(call))
                .unwrap_or(Ok(Vec::new()))
        }

        fn talk(&self, call: &Call, stop: &Stop, hears: &mut dyn FnMut(&str) -> Answer) -> Result<(), Fail> {
            self.calls.lock().unwrap().push(call.words());
            *self.talking.lock().unwrap() += 1;
            let ended = self.goes_through(stop, hears);
            *self.talking.lock().unwrap() -= 1;
            self.talked.store(true, Ordering::Relaxed);
            ended
        }

        fn find(&self, program: &str) -> Option<PathBuf> {
            Some(PathBuf::from(program))
        }

        fn open(&self, what: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("open {what}"));
            Ok(())
        }
    }

    impl Acted {
        fn goes_through(&self, stop: &Stop, hears: &mut dyn FnMut(&str) -> Answer) -> Result<(), Fail> {
            let at = {
                let mut turns = self.turns.lock().unwrap();
                *turns += 1;
                *turns - 1
            };
            let mut said = Vec::new();
            for turn in self.talks.get(at).into_iter().flatten() {
                let mut piece = "";
                match turn {
                    Turn::Fails(why) => return Err(Fail::Said((*why).to_owned())),
                    Turn::Says(words) => piece = words,
                    Turn::Hears(_) | Turn::Hangs => {}
                }
                loop {
                    if stop.stopped() {
                        return Err(Fail::Stopped);
                    }
                    match hears(std::mem::take(&mut piece)) {
                        Answer::Ends => return Err(Fail::Stopped),
                        Answer::Says(bytes) => said.extend(bytes),
                        Answer::Nothing => {}
                    }
                    match turn {
                        Turn::Says(_) => break,
                        Turn::Hears(words) if !said.is_empty() => {
                            assert_eq!(String::from_utf8(std::mem::take(&mut said)).unwrap(), *words);
                            break;
                        }
                        _ => thread::sleep(Duration::from_millis(5)),
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_tool_answers_its_output_and_a_failure_has_its_last_words() {
        let tools = Real::default();
        let sh = |script: &str| Call::new("sh").args(["-c", script]);
        let mut heard = Vec::new();
        let wrote = tools.run(&sh("echo one; echo two >&2"), &Stop::default(), &mut |l| {
            heard.push(l.to_owned());
        });
        assert_eq!(wrote, Ok(b"one\n".to_vec()));
        heard.sort();
        assert_eq!(heard, ["one", "two"]);
        let bad = tools.run(
            &sh("echo no room >&2; exit 3"),
            &Stop::default(),
            &mut |_| {},
        );
        let Err(Fail::Said(said)) = bad else {
            panic!("{bad:?}")
        };
        assert!(
            said.starts_with("no room\n") && said.contains('3'),
            "{said}"
        );
        let none = tools.run(&Call::new("h2-no-such-tool"), &Stop::default(), &mut |_| {});
        assert_eq!(none, Err(Fail::Missing("h2-no-such-tool".to_owned())));
    }

    #[test]
    fn stopping_ends_a_tool_and_what_it_started() {
        let stop = Stop::default();
        let asked = stop.clone();
        // It is stopped by its own first line, so the test waits for nothing.
        let ended = Real::default().run(
            &Call::new("sh").args(["-c", "echo up; sleep 60 & wait"]),
            &stop,
            &mut |_| asked.stop(),
        );
        assert_eq!(ended, Err(Fail::Stopped));
    }

    /// The question has no line's end, as many have none.
    #[test]
    fn a_tool_that_asks_is_answered_while_it_runs() {
        let asks = Call::new("sh").args(["-c", "printf 'Code: '; read code; test \"$code\" = 42 || { echo wrong; exit 4; }"]);
        let with = |answer: &'static str| {
            let (mut heard, mut said) = (String::new(), false);
            Real::default().talk(&asks, &Stop::default(), &mut |piece| {
                heard.push_str(piece);
                if said || !heard.contains("Code:") {
                    return Answer::Nothing;
                }
                said = true;
                Answer::Says(answer.as_bytes().to_vec())
            })
        };
        assert_eq!(with("42\n"), Ok(()));
        let Err(Fail::Said(why)) = with("41\n") else { panic!("it took the wrong one") };
        assert!(why.contains("wrong") && !why.contains("41"), "{why}");
    }

    #[test]
    fn a_tool_that_waits_for_an_answer_is_ended() {
        let waits = Call::new("sh").args(["-c", "printf 'Code: '; read code"]);
        let ended = Real::default().talk(&waits, &Stop::default(), &mut |piece| {
            if piece.is_empty() { Answer::Nothing } else { Answer::Ends }
        });
        assert_eq!(ended, Err(Fail::Stopped));
        let stop = Stop::default();
        let asked = stop.clone();
        let stopped = Real::default().talk(&waits, &stop, &mut |_| {
            asked.stop();
            Answer::Nothing
        });
        assert_eq!(stopped, Err(Fail::Stopped));
    }

    #[test]
    fn what_is_given_to_a_tool_reaches_it() {
        let call = Call::new("cat").input(b"kept to itself");
        assert!(!call.words().contains("kept"), "never in words");
        let wrote = Real::default().run(&call, &Stop::default(), &mut |_| {});
        assert_eq!(wrote, Ok(b"kept to itself".to_vec()));
    }
}
