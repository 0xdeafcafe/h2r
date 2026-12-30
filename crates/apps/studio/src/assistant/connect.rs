//! How the assistant is reached: the programs on this machine, whether they
//! are signed in, their own sign-in, and the owner's API keys
//! (docs/apps/studio/assistant.md, "Connections").
//!
//! Studio asks a program whether it is signed in and reads the yes or no of
//! the answer. It never sees a password, a token or a page of the sign-in:
//! those are the program's, in the Terminal and the browser.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use host_shell::{Host, host, vault};

use super::conversation::{Choice, Way};
use super::extras::{Server, Tool};
use super::ollama::{self, Pull};
use super::pipe::{Starter, system};
use super::usage::{self, Usages};
use crate::app::rush_bin;
use crate::app::rush_run::{Invocation, Runner, path_env, system_runner};
use crate::app::rush_session::{Harness, INSTALL_URL};

/// How old an answer can be before the panel asks again: a yes, and a no,
/// which the owner is likely changing.
const STALE: [Duration; 2] = [Duration::from_secs(600), Duration::from_secs(15)];
/// The same of a no about the one the owner is getting ready while Guilty
/// Spark waits for it.
const SOON: Duration = Duration::from_secs(3);

/// Older clients sometimes report a failed sign-in as a plain diagnostic.
/// It can contain a sign-in URL or the end of a key. Never quote it back.
pub(super) fn sign_in_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "unauthorized", "not logged in", "not signed in", "sign in again", "log in again",
        "authentication", "api key", "api_key", "refresh token", "oauth", "/login", "bearer ",
    ]
    .iter()
    .any(|hint| lower.contains(hint)) || lower.split_whitespace().any(|word| word.starts_with("sk-"))
}

/// The ways one can answer.
pub const SIGNED_IN: &str = "Signed in";
pub const KEYED: &str = "On your API key";
pub const HERE: &str = "On this computer";

/// How a connection stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Looking,
    /// The program is not on this machine.
    Missing,
    SignedOut,
    /// Ollama is installed, and does not run.
    Asleep,
    /// Ollama runs, and has no model that can answer, or not the one chosen.
    NoModel,
    /// It can answer, and with whose account.
    Ready(&'static str),
}

impl Standing {
    pub fn words(&self) -> &'static str {
        match self {
            Standing::Looking => "Looking for it",
            Standing::Missing => "Not installed",
            Standing::SignedOut => "Signed out",
            Standing::Asleep => "Installed, not running",
            Standing::NoModel => "Needs a model",
            Standing::Ready(how) => how,
        }
    }

    pub fn ready(&self) -> bool {
        matches!(self, Standing::Ready(_))
    }
}

/// The program `choice` runs.
pub fn program(choice: Choice) -> &'static str {
    match choice.way {
        Way::Rush => "rush",
        Way::Ollama => "ollama",
        _ => choice.runs.id(),
    }
}

/// Where that program comes from.
pub fn install_url(choice: Choice) -> &'static str {
    match (choice.way, choice.runs) {
        (Way::Rush, _) => INSTALL_URL,
        (Way::Ollama, _) => ollama::GET,
        (_, Harness::Claude) => "https://code.claude.com/docs/en/setup",
        (_, Harness::Codex) => "https://developers.openai.com/codex/cli",
    }
}

/// What a way cannot do, said where it is chosen.
pub fn limits(choice: Choice) -> &'static [&'static str] {
    match (choice.way, choice.runs) {
        (Way::Claude, _) => &["Change an earlier message and Claude begins again: it is told what was said, not what its tools found."],
        (Way::Codex, _) => &["Codex mostly asks its questions as text, with no choices to pick from."],
        (Way::Rush, Harness::Claude) => &["Rush picks the account, so a key kept here is not used.", "Change an earlier message and Claude begins again."],
        (Way::Rush, Harness::Codex) => &["Rush picks the account, so a key kept here is not used."],
        (Way::Ollama, _) => &[
            "It answers and points. It does not change your level, and it sees no pictures.",
            "It runs on this computer with no account, and its answers are simpler.",
        ],
    }
}

/// What goes before a program's own arguments.
pub fn prefix(choice: Choice) -> Vec<String> {
    match choice.way {
        Way::Rush => vec!["spawn".to_owned(), choice.runs.id().to_owned()],
        _ => Vec::new(),
    }
}

fn status_args(choice: Choice) -> Vec<String> {
    let args = choice.runs.status_args();
    // `Harness` has them as Rush takes them: `spawn <program> ...`.
    match choice.way {
        Way::Rush => args,
        _ => args[2..].to_vec(),
    }
}

fn sign_in_args(choice: Choice) -> Vec<String> {
    let args = choice.runs.sign_in_args();
    match choice.way {
        Way::Rush => args,
        _ => args[2..].to_vec(),
    }
}

/// The owner's keys, by program.
pub trait Keys: Send + Sync {
    fn get(&self, of: Harness) -> Option<String>;
    /// An empty one takes it out.
    fn set(&self, of: Harness, key: &str) -> Result<(), String>;
    /// Key `key` of the added server `server` ([`super::extras::Server`]).
    fn secret(&self, server: &str, key: &str) -> Option<String>;
    /// An empty one takes it out.
    fn set_secret(&self, server: &str, key: &str, value: &str) -> Result<(), String>;
}

/// The name `of`'s key is kept under. Windows keeps one secret to a name.
fn service(of: Harness) -> String {
    format!("ick-assistant-{}", of.id())
}

/// The name a key of an added server is kept under.
fn secret(server: &str, key: &str) -> String {
    format!("ick-tools-{server}-{key}")
}

const ACCOUNT: &str = "api-key";

/// Where this system keeps passwords.
pub(super) struct Vault;

impl Keys for Vault {
    fn get(&self, of: Harness) -> Option<String> {
        vault::read(&service(of), ACCOUNT)
    }

    fn set(&self, of: Harness, key: &str) -> Result<(), String> {
        if key.is_empty() {
            return vault::forget(&service(of), ACCOUNT);
        }
        if !key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
            return Err("That is not a key: it has characters no key has".to_owned());
        }
        vault::keep(&service(of), ACCOUNT, key)
    }

    fn secret(&self, server: &str, key: &str) -> Option<String> {
        let kept = vault::read(&secret(server, key), ACCOUNT)?;
        String::from_utf8(URL_SAFE_NO_PAD.decode(kept).ok()?).ok()
    }

    fn set_secret(&self, server: &str, key: &str, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return vault::forget(&secret(server, key), ACCOUNT);
        }
        // The system keeps letters, digits, - and _ alone.
        vault::keep(&secret(server, key), ACCOUNT, &URL_SAFE_NO_PAD.encode(value))
    }
}

/// What this machine does for the assistant. The tests put their own in.
#[derive(Clone)]
pub struct Machine {
    pub find: Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>,
    pub run: Runner,
    pub start: Starter,
    /// Opens a file with the program for it.
    pub open: Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>,
    pub keys: Arc<dyn Keys>,
    /// Ollama on this machine.
    pub ollama: Arc<dyn ollama::Server>,
    /// The text behind a link.
    pub text: Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>,
    /// Asks an added server, given its keys, what it brings.
    pub tools: Arc<dyn Fn(&Server, Vec<(String, String)>) -> Result<Vec<Tool>, String> + Send + Sync>,
    /// Asks a program how much of its plan is used.
    pub usage: usage::Reader,
}

impl Machine {
    /// The headless assistant's sign-in answers, with no executable, network
    /// or password store behind them.
    pub(crate) fn signed_in_stand_in() -> Self {
        Self {
            find: Arc::new(|name| Some(PathBuf::from("/apps").join(name))),
            run: Arc::new(|inv| {
                let codex = inv.program.ends_with("codex") || inv.args.iter().any(|a| a == "codex");
                Ok((true, if codex { "Logged in using ChatGPT" } else { r#"{"loggedIn":true}"# }.to_owned()))
            }),
            usage: Arc::new(|choice, _, _| Ok(usage::stand_in(choice))),
            ..Self::empty()
        }
    }

    /// This one. A test of the rest of Studio finds nothing on it, so that
    /// none starts a real conversation.
    pub fn this() -> Self {
        if cfg!(test) {
            return Self::empty();
        }
        Self {
            find: Arc::new(find),
            run: system_runner(),
            start: system(),
            open: Arc::new(open),
            keys: Arc::new(Vault),
            ollama: Arc::new(ollama::Local),
            text: Arc::new(text),
            tools: Arc::new(super::serve::tools),
            usage: usage::reader(system_runner(), system()),
        }
    }

    /// One with no program and no key.
    fn empty() -> Self {
        struct NoKeys;
        impl Keys for NoKeys {
            fn get(&self, _: Harness) -> Option<String> {
                None
            }
            fn set(&self, _: Harness, _: &str) -> Result<(), String> {
                Err("no key is kept in a test".to_owned())
            }
            fn secret(&self, _: &str, _: &str) -> Option<String> {
                None
            }
            fn set_secret(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
                Err("no key is kept in a test".to_owned())
            }
        }
        Self {
            ollama: Arc::new(Posed(Standing::Missing)),
            find: Arc::new(|_| None),
            run: Arc::new(|_| Err(std::io::Error::other("no program in a test"))),
            start: Arc::new(|_| Err("no program in a test".to_owned())),
            open: Arc::new(|_| Err("no program in a test".to_owned())),
            keys: Arc::new(NoKeys),
            text: Arc::new(|_| Err("no web in a test".to_owned())),
            tools: Arc::new(|_, _| Err("no server in a test".to_owned())),
            usage: Arc::new(|_, _, _| Err("no program in a test".to_owned())),
        }
    }
}

/// An Ollama that stands as it is told to, for the tests and for pictures of
/// a page.
struct Posed(Standing);

impl ollama::Server for Posed {
    fn models(&self) -> Option<Vec<ollama::Model>> {
        match self.0 {
            Standing::Ready(_) => Some(vec![ollama::Model { name: "qwen3:8b".into(), tools: true, away: false }]),
            Standing::NoModel => Some(Vec::new()),
            _ => None,
        }
    }

    /// Two fifths of it come, and no more.
    fn pull(&self, _: &str, each: &mut dyn FnMut(serde_json::Value) -> bool) -> Result<(), String> {
        while each(serde_json::json!({"status": "pulling", "digest": "sha256:0", "total": 5_200_000_000_u64, "completed": 2_100_000_000_u64})) {
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    fn chat(&self, _: &serde_json::Value, _: &mut dyn FnMut(serde_json::Value) -> bool) -> Result<(), String> {
        Err("There is no Ollama behind a picture of a page".to_owned())
    }
}

/// The program a shell on this machine would run.
pub(super) fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = host_shell::program::find(name, &rush_bin::search_dirs(&path, std::env::home_dir().as_deref()), Path::is_file);
    found.or_else(|| if name == "ollama" { ollama::beside() } else { None })
}

/// The text of a page, from its own address alone or another secure one.
fn text(url: &str) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new().https_only(true).timeout(Duration::from_secs(30)).build();
    let page = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("The link was not fetched: it answered with error {code}"),
        ureq::Error::Transport(e) => format!("The link was not fetched: {}", e.kind()),
    })?;
    page.into_string().map_err(|e| format!("The link was not fetched: {e}"))
}

fn open(file: &Path) -> Result<(), String> {
    // A file of commands opens in a terminal on these two. Elsewhere it is
    // a text like another.
    match host() {
        Host::Mac | Host::Windows => host_shell::files::open(file),
        _ => Err("ick can't open a terminal on this computer".to_owned()),
    }
}

/// Whether `choice` can answer. `keyed` is a key of the owner's for it, and
/// `model` the one they chose.
fn look(machine: &Machine, choice: Choice, keyed: bool, model: Option<&str>) -> Standing {
    if choice.way == Way::Ollama {
        return match machine.ollama.models() {
            Some(all) if ollama::pick(&all, model).is_some() => Standing::Ready(HERE),
            Some(_) => Standing::NoModel,
            None if (machine.find)(program(choice)).is_some() => Standing::Asleep,
            None => Standing::Missing,
        };
    }
    let Some(program) = (machine.find)(program(choice)) else { return Standing::Missing };
    if keyed && choice.way != Way::Rush {
        return Standing::Ready(KEYED);
    }
    let asked = Invocation::new(&program, status_args(choice), &path_env(&program));
    match (machine.run)(&asked) {
        Ok((ok, out)) if choice.runs.signed_in(ok, &out) => Standing::Ready(SIGNED_IN),
        _ => Standing::SignedOut,
    }
}

/// How each connection stands, looked up off the window's thread.
pub struct Links {
    pub machine: Machine,
    /// The last answer about each, and when it came. None asks again, and
    /// goes on with that answer until the new one is there.
    seen: HashMap<Choice, (Standing, Option<Instant>)>,
    coming: HashMap<Choice, Receiver<Standing>>,
    /// The one the owner is getting ready: it is looked for more often.
    pub(crate) awaited: Option<Choice>,
    /// A model Ollama downloads.
    pub pull: Option<Pull>,
    /// How much of each plan is used.
    pub(crate) usage: Usages,
}

impl Default for Links {
    fn default() -> Self {
        Self { machine: Machine::this(), seen: HashMap::new(), coming: HashMap::new(), awaited: None, pull: None, usage: Usages::default() }
    }
}

impl Links {
    pub fn with(machine: Machine) -> Self {
        Self { machine, ..Self::default() }
    }

    pub(crate) fn signed_in_stand_in() -> Self {
        Self {
            machine: Machine::signed_in_stand_in(),
            seen: Choice::ALL.into_iter().map(|choice| (choice, (Standing::Ready(SIGNED_IN), Some(Instant::now())))).collect(),
            usage: Usages::stand_in(),
            ..Self::default()
        }
    }

    /// Connections that stand as `all` says, and the rest missing, for a
    /// picture of a page. No program and no server is behind them.
    pub(crate) fn posed(all: &[(Choice, Standing)]) -> Self {
        let of = |choice: Choice| all.iter().find(|(c, _)| *c == choice).map_or(Standing::Missing, |(_, s)| s.clone());
        let programs = Choice::ALL.map(|c| (program(c), of(c)));
        let stands = move |name: &str| programs.iter().find(|(p, s)| *p == name && *s != Standing::Missing).map(|(_, s)| s.clone());
        let found = stands.clone();
        Self {
            machine: Machine {
                find: Arc::new(move |name| found(name).map(|_| PathBuf::from("/apps").join(name))),
                run: Arc::new(move |inv| {
                    let name = inv.program.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    let says = if name == "codex" { "Logged in using ChatGPT" } else { r#"{"loggedIn":true}"# };
                    Ok(if stands(name).is_some_and(|s| s.ready()) { (true, says.to_owned()) } else { (false, String::new()) })
                }),
                open: Arc::new(|_| Ok(())),
                ollama: Arc::new(Posed(of(Choice::OLLAMA))),
                ..Machine::empty()
            },
            seen: Choice::ALL.map(|c| (c, (of(c), Some(Instant::now())))).into(),
            usage: Usages::stand_in(),
            ..Self::default()
        }
    }

    /// The plan of `choice` as one that is used up until `at`, for a picture.
    pub(crate) fn used_up_stand_in(&mut self, choice: Choice, at: u64) {
        self.usage.used_up_stand_in(choice, at);
    }

    /// How `choice` stands, asked for again when that is old.
    pub fn standing(&mut self, choice: Choice, keyed: bool, model: Option<&str>) -> Standing {
        let lasts = |s: &Standing| match s.ready() {
            false if self.awaited == Some(choice) => SOON,
            ready => STALE[usize::from(!ready)],
        };
        let old = self.seen.get(&choice).is_none_or(|(s, at)| at.is_none_or(|at| at.elapsed() > lasts(s)));
        if old && !self.coming.contains_key(&choice) {
            let (tx, rx) = mpsc::channel();
            let (machine, model) = (self.machine.clone(), model.map(str::to_owned));
            let spawned = std::thread::Builder::new().name("assistant-look".into()).spawn(move || {
                let _ = tx.send(look(&machine, choice, keyed, model.as_deref()));
                #[cfg(any(unix, windows))]
                crate::api::server::wake();
            });
            if spawned.is_ok() {
                self.coming.insert(choice, rx);
            }
        }
        self.seen(choice)
    }

    /// The last answer about `choice`.
    pub fn seen(&self, choice: Choice) -> Standing {
        self.seen.get(&choice).map_or(Standing::Looking, |(s, _)| s.clone())
    }

    /// Ask again about all of them.
    pub fn look_again(&mut self) {
        self.seen.clear();
        self.coming.clear();
        // It can be another account from now on.
        self.usage = Usages::default();
    }

    pub fn poll(&mut self) {
        self.usage.poll();
        let seen = &mut self.seen;
        self.coming.retain(|choice, rx| {
            let standing = match rx.try_recv() {
                Ok(s) => s,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Standing::Missing,
            };
            seen.insert(*choice, (standing, Some(Instant::now())));
            false
        });
        if self.pull.as_mut().is_some_and(Pull::poll) {
            self.pull = None;
            self.coming.remove(&Choice::OLLAMA);
            if let Some((_, at)) = self.seen.get_mut(&Choice::OLLAMA) {
                *at = None;
            }
        }
    }

    /// Has Ollama download `model`, which is `bytes` large.
    pub(super) fn download(&mut self, model: &str, bytes: u64) -> Result<(), String> {
        self.pull = Some(Pull::start(self.machine.ollama.clone(), model, bytes)?);
        Ok(())
    }

    /// Opens the program's own sign-in in the Terminal. `dir` is where the
    /// file that starts it goes. When there is no Terminal to open, the
    /// error has the command to type.
    pub fn sign_in(&mut self, choice: Choice, dir: &Path) -> Result<(), String> {
        if choice.way == Way::Ollama {
            return Err("Ollama has no account to sign in to here: it runs on this computer".to_owned());
        }
        let found = (self.machine.find)(program(choice)).ok_or_else(|| format!("There is no {} on this machine", program(choice)))?;
        let (ending, text, command) = script(host(), &found, &sign_in_args(choice));
        let file = dir.join(format!("sign-in-{}.{ending}", choice.id()));
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            std::fs::write(&file, text)?;
            #[cfg(unix)]
            std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            Ok(())
        };
        self.look_again();
        write().map_err(|e| e.to_string()).and_then(|()| (self.machine.open)(&file)).map_err(|why| format!("{why}. In a terminal, run: {command}"))
    }
}

/// The file that runs `program` in a terminal of `host`: its ending, what is
/// in it, and the command by itself.
fn script(host: Host, program: &Path, args: &[String]) -> (&'static str, String, String) {
    let words = std::iter::once(program.display().to_string()).chain(args.iter().cloned());
    if host == Host::Windows {
        // An argument here is a word of [`Harness::sign_in_args`], and a path
        // on Windows has no quote in it.
        let command = words.map(|w| if w.contains(' ') { format!("\"{w}\"") } else { w }).collect::<Vec<_>>().join(" ");
        return ("cmd", format!("@echo off\r\ncall {}\r\npause\r\n", command.replace('%', "%%")), command);
    }
    let command = words.map(|w| quoted(&w)).collect::<Vec<_>>().join(" ");
    ("command", format!("#!/bin/sh\n{command}\n"), command)
}

/// `word` as a shell takes it whole.
fn quoted(word: &str) -> String {
    if !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn machine(answer: &'static str, asked: Arc<Mutex<Vec<Invocation>>>) -> Machine {
        Machine {
            find: Arc::new(|name| (name != "codex").then(|| PathBuf::from("/apps").join(name))),
            run: Arc::new(move |inv| {
                asked.lock().unwrap().push(inv.clone());
                Ok((true, answer.to_owned()))
            }),
            ..Machine::empty()
        }
    }

    #[test]
    fn a_connection_is_missing_signed_out_or_ready() {
        let asked: Arc<Mutex<Vec<Invocation>>> = Arc::default();
        let m = machine(r#"{"loggedIn": true}"#, asked.clone());
        let [claude, codex, rush, ..] = Choice::ALL;
        assert_eq!(look(&m, claude, false, None), Standing::Ready("Signed in"));
        assert_eq!(look(&m, codex, false, None), Standing::Missing);
        assert_eq!(look(&m, rush, true, None), Standing::Ready("Signed in"), "a key is not Rush's");
        let args: Vec<Vec<String>> = asked.lock().unwrap().iter().map(|i| i.args.clone()).collect();
        assert_eq!(args, [vec!["auth", "status", "--json"], vec!["spawn", "claude", "auth", "status", "--json"]]);
        assert_eq!(look(&m, claude, true, None), Standing::Ready("On your API key"));
        assert_eq!(asked.lock().unwrap().len(), 2, "with a key nobody is asked who is signed in");
        assert_eq!(look(&machine(r#"{"loggedIn": false}"#, asked), claude, false, None), Standing::SignedOut);
    }

    #[test]
    fn ollama_is_missing_asleep_without_a_model_or_ready() {
        let m = |found: bool, stands: Standing| Machine {
            find: Arc::new(move |name| (found && name == "ollama").then(|| "/apps/ollama".into())),
            ollama: Arc::new(Posed(stands)),
            ..Machine::empty()
        };
        let stands = |m: &Machine, model| look(m, Choice::OLLAMA, true, model);
        assert_eq!(stands(&m(false, Standing::Missing), None), Standing::Missing);
        assert_eq!(stands(&m(true, Standing::Asleep), None), Standing::Asleep);
        assert_eq!(stands(&m(true, Standing::NoModel), None), Standing::NoModel);
        assert_eq!(stands(&m(true, Standing::Ready(HERE)), None), Standing::Ready(HERE));
        assert_eq!(stands(&m(false, Standing::Ready(HERE)), None), Standing::Ready(HERE), "it answers, wherever its program is");
        assert_eq!(stands(&m(true, Standing::Ready(HERE)), Some("llama3.2")), Standing::NoModel, "the one that was chosen is gone");
        assert!(Links::with(m(true, Standing::Asleep)).sign_in(Choice::OLLAMA, Path::new("/nowhere")).is_err());
    }

    #[test]
    fn a_posed_connection_stands_as_it_is_told_and_is_looked_up_the_same() {
        let all = [(Choice::ALL[0], Standing::SignedOut), (Choice::ALL[1], Standing::Ready(SIGNED_IN)), (Choice::OLLAMA, Standing::NoModel)];
        let links = Links::posed(&all);
        for choice in [Choice::ALL[0], Choice::ALL[1], Choice::OLLAMA] {
            let wants = all.iter().find(|(c, _)| *c == choice).map(|(_, s)| s.clone()).unwrap();
            assert_eq!(links.seen(choice), wants);
            assert_eq!(look(&links.machine, choice, false, None), wants, "{}", choice.id());
        }
        assert_eq!(links.seen(Choice::ALL[2]), Standing::Missing);
    }

    #[test]
    fn a_sign_in_is_the_programs_own_in_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let opened: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = opened.clone();
        let mut m = machine("", Arc::default());
        m.open = Arc::new(move |file| {
            log.lock().unwrap().push(std::fs::read_to_string(file).unwrap());
            Ok(())
        });
        let mut links = Links::with(m);
        links.sign_in(Choice::ALL[0], dir.path()).unwrap();
        links.sign_in(Choice::ALL[2], dir.path()).unwrap();
        let run = |args: &[&str], name: &str| script(host(), &Path::new("/apps").join(name), &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let texts = [run(&["auth", "login"], "claude").1, run(&["spawn", "claude", "auth", "login"], "rush").1];
        assert_eq!(*opened.lock().unwrap(), texts);
        links.machine.open = Arc::new(|_| Err("No Terminal".to_owned()));
        assert_eq!(links.sign_in(Choice::ALL[0], dir.path()).unwrap_err(), format!("No Terminal. In a terminal, run: {}", run(&["auth", "login"], "claude").2));
        assert!(links.sign_in(Choice::ALL[1], dir.path()).unwrap_err().contains("no codex"));
    }

    #[test]
    fn the_sign_in_is_a_file_each_system_runs_in_a_terminal() {
        let args = ["auth", "login"].map(str::to_owned);
        assert_eq!(script(Host::Mac, Path::new("/a b/claude"), &args).1, "#!/bin/sh\n'/a b/claude' auth login\n");
        let (ending, text, command) = script(Host::Windows, Path::new("C:/A b/claude.exe"), &args);
        assert_eq!((ending, command.as_str()), ("cmd", "\"C:/A b/claude.exe\" auth login"));
        assert_eq!(text, "@echo off\r\ncall \"C:/A b/claude.exe\" auth login\r\npause\r\n");
    }

    #[test]
    fn a_shell_takes_an_odd_path_whole() {
        assert_eq!(quoted("/a b/it's"), r"'/a b/it'\''s'");
    }
}
