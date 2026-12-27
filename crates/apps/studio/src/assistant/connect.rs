//! How the assistant is reached: the programs on this machine, whether they
//! are signed in, their own sign-in, and the keys in the Keychain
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

use super::conversation::{Choice, Way};
use super::pipe::{Starter, system};
use crate::app::rush_bin;
use crate::app::rush_run::{Invocation, Runner, path_env, system_runner};
use crate::app::rush_session::{Harness, INSTALL_URL};

/// How old an answer can be before the panel asks again: a yes, and a no,
/// which the owner is likely changing.
const STALE: [Duration; 2] = [Duration::from_secs(600), Duration::from_secs(15)];

/// How a connection stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Looking,
    /// The program is not on this machine.
    Missing,
    SignedOut,
    /// It can answer, and with whose account.
    Ready(&'static str),
}

impl Standing {
    pub fn words(&self) -> &'static str {
        match self {
            Standing::Looking => "Looking for it",
            Standing::Missing => "Not installed",
            Standing::SignedOut => "Signed out",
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
        _ => choice.runs.id(),
    }
}

/// Where that program comes from.
pub fn install_url(choice: Choice) -> &'static str {
    match (choice.way, choice.runs) {
        (Way::Rush, _) => INSTALL_URL,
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
}

/// The Keychain service they are under.
const SERVICE: &str = "ick-assistant";

struct Keychain;

impl Keys for Keychain {
    fn get(&self, of: Harness) -> Option<String> {
        crate::app::keychain::get(SERVICE, of.id())
    }

    fn set(&self, of: Harness, key: &str) -> Result<(), String> {
        use crate::app::keychain;
        if key.is_empty() {
            return keychain::clear(SERVICE, of.id()).then_some(()).ok_or_else(|| "The key is still in the Keychain: it would not go".to_owned());
        }
        if !keychain::HERE {
            return Err("Keys are kept in the macOS Keychain, which this machine lacks".to_owned());
        }
        if !keychain::takes(key) {
            return Err("That is not a key: it has characters no key has".to_owned());
        }
        keychain::set(SERVICE, of.id(), key).then_some(()).ok_or_else(|| "The Keychain did not take the key".to_owned())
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
}

impl Machine {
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
            keys: Arc::new(Keychain),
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
                Err("no Keychain in a test".to_owned())
            }
        }
        Self {
            find: Arc::new(|_| None),
            run: Arc::new(|_| Err(std::io::Error::other("no program in a test"))),
            start: Arc::new(|_| Err("no program in a test".to_owned())),
            open: Arc::new(|_| Err("no program in a test".to_owned())),
            keys: Arc::new(NoKeys),
        }
    }
}

/// The program a shell on this machine would run.
fn find(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    rush_bin::search_dirs(&path, home.as_deref()).into_iter().map(|d| d.join(&name)).find(|p| p.is_file())
}

fn open(file: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Studio opens a terminal on a Mac only".to_owned());
    }
    let out = std::process::Command::new("/usr/bin/open").arg(file).status().map_err(|e| e.to_string())?;
    out.success().then_some(()).ok_or_else(|| "The Terminal did not open".to_owned())
}

/// Whether `choice` can answer. `keyed` is a key of the owner's for it.
fn look(machine: &Machine, choice: Choice, keyed: bool) -> Standing {
    let Some(program) = (machine.find)(program(choice)) else { return Standing::Missing };
    if keyed && choice.way != Way::Rush {
        return Standing::Ready("On your API key");
    }
    let asked = Invocation::new(&program, status_args(choice), &path_env(&program));
    match (machine.run)(&asked) {
        Ok((ok, out)) if choice.runs.signed_in(ok, &out) => Standing::Ready("Signed in"),
        _ => Standing::SignedOut,
    }
}

/// How each connection stands, looked up off the window's thread.
pub struct Links {
    pub machine: Machine,
    seen: HashMap<Choice, (Standing, Instant)>,
    coming: HashMap<Choice, Receiver<Standing>>,
}

impl Default for Links {
    fn default() -> Self {
        Self { machine: Machine::this(), seen: HashMap::new(), coming: HashMap::new() }
    }
}

impl Links {
    pub fn with(machine: Machine) -> Self {
        Self { machine, ..Self::default() }
    }

    /// How `choice` stands, asked for again when that is old.
    pub fn standing(&mut self, choice: Choice, keyed: bool) -> Standing {
        let old = self.seen.get(&choice).is_none_or(|(s, at)| at.elapsed() > STALE[usize::from(!s.ready())]);
        if old && !self.coming.contains_key(&choice) {
            let (tx, rx) = mpsc::channel();
            let machine = self.machine.clone();
            let spawned = std::thread::Builder::new().name("assistant-look".into()).spawn(move || {
                let _ = tx.send(look(&machine, choice, keyed));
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
    }

    pub fn poll(&mut self) {
        let seen = &mut self.seen;
        self.coming.retain(|choice, rx| {
            let standing = match rx.try_recv() {
                Ok(s) => s,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Standing::Missing,
            };
            seen.insert(*choice, (standing, Instant::now()));
            false
        });
    }

    /// Opens the program's own sign-in in the Terminal. `dir` is where the
    /// file that starts it goes. When there is no Terminal to open, the
    /// error has the command to type.
    pub fn sign_in(&mut self, choice: Choice, dir: &Path) -> Result<(), String> {
        let found = (self.machine.find)(program(choice)).ok_or_else(|| format!("There is no {} on this machine", program(choice)))?;
        let mut command = quoted(&found.display().to_string());
        for arg in sign_in_args(choice) {
            command.push(' ');
            command.push_str(&quoted(&arg));
        }
        let file = dir.join(format!("sign-in-{}.command", choice.id()));
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            std::fs::write(&file, format!("#!/bin/sh\n{command}\n"))?;
            #[cfg(unix)]
            std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            Ok(())
        };
        self.look_again();
        write().map_err(|e| e.to_string()).and_then(|()| (self.machine.open)(&file)).map_err(|why| format!("{why}. In a terminal, run: {command}"))
    }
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
        let [claude, codex, rush, _] = Choice::ALL;
        assert_eq!(look(&m, claude, false), Standing::Ready("Signed in"));
        assert_eq!(look(&m, codex, false), Standing::Missing);
        assert_eq!(look(&m, rush, true), Standing::Ready("Signed in"), "a key is not Rush's");
        let args: Vec<Vec<String>> = asked.lock().unwrap().iter().map(|i| i.args.clone()).collect();
        assert_eq!(args, [vec!["auth", "status", "--json"], vec!["spawn", "claude", "auth", "status", "--json"]]);
        assert_eq!(look(&m, claude, true), Standing::Ready("On your API key"));
        assert_eq!(asked.lock().unwrap().len(), 2, "with a key nobody is asked who is signed in");
        assert_eq!(look(&machine(r#"{"loggedIn": false}"#, asked), claude, false), Standing::SignedOut);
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
        assert_eq!(*opened.lock().unwrap(), ["#!/bin/sh\n/apps/claude auth login\n", "#!/bin/sh\n/apps/rush spawn claude auth login\n"]);
        links.machine.open = Arc::new(|_| Err("No Terminal".to_owned()));
        assert_eq!(links.sign_in(Choice::ALL[0], dir.path()).unwrap_err(), "No Terminal. In a terminal, run: /apps/claude auth login");
        assert!(links.sign_in(Choice::ALL[1], dir.path()).unwrap_err().contains("no codex"));
    }

    #[test]
    fn a_shell_takes_an_odd_path_whole() {
        assert_eq!(quoted("/a b/it's"), r"'/a b/it'\''s'");
    }
}
