//! The `rush` plumbing the Chat and the Director share: finding `rush`,
//! its version, the signed-in accounts, running a `rush` command and the
//! argument lists of the `rush session` commands Studio builds
//! (docs/apps/studio/studio-chat.md, "Interfaces").
//!
//! The Chat never builds [`stop_args`]; the Director stops its own session.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use super::chat_session::{self, Accounts, Harness, short_id};
use super::rush_bin::{self, Version};

/// One `rush` run.
#[derive(Clone, Debug, PartialEq)]
pub struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Text for the program's stdin (`rush session send`).
    pub input: Option<String>,
}

impl Invocation {
    /// `args` run by `rush` with `env` and no stdin.
    pub fn new(rush: &Path, args: Vec<String>, env: &[(String, String)]) -> Self {
        Self {
            program: rush.to_owned(),
            args,
            env: env.to_vec(),
            input: None,
        }
    }
}

/// Runs an invocation: whether it exited 0, and what it printed.
pub type Runner = Arc<dyn Fn(&Invocation) -> io::Result<(bool, String)> + Send + Sync>;

/// The runner that starts the process, without an agent's own `RUSH_*` or
/// `CLAUDE*` variables.
pub fn system_runner() -> Runner {
    Arc::new(|inv: &Invocation| {
        let mut cmd = std::process::Command::new(&inv.program);
        for k in chat_session::inherited_agent_env() {
            cmd.env_remove(k);
        }
        cmd.args(&inv.args)
            .envs(inv.env.iter().map(|(k, v)| (k, v)))
            .stdin(if inv.input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        if let (Some(text), Some(mut stdin)) = (&inv.input, child.stdin.take()) {
            use std::io::Write;
            stdin.write_all(text.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        // Successful JSON is stdout only. Diagnostics go to stderr.
        if !out.status.success() || text.is_empty() {
            text.push_str(&String::from_utf8_lossy(&out.stderr));
        }
        Ok((out.status.success(), text.trim().to_owned()))
    })
}

/// The `rush` executable, searched in `rush_bin::search_dirs` order: the
/// one a shell on this Mac runs, not whichever install the app's PATH lists
/// first (a Studio opened from Finder has a short PATH).
pub fn find_rush() -> Result<PathBuf, String> {
    let name = format!("rush{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    rush_bin::search_dirs(&path, home.as_deref())
        .into_iter()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "no rush in /opt/homebrew/bin, ~/.local/bin, PATH, /usr/local/bin or ~/.cargo/bin"
                .to_owned()
        })
}

/// PATH with rush's folder first, so rush finds its agents as the shell would.
pub fn path_env(rush: &Path) -> Vec<(String, String)> {
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(dir) = rush.parent()
        && !dirs.iter().any(|d| d == dir)
    {
        dirs.insert(0, dir.to_owned());
    }
    match std::env::join_paths(dirs) {
        Ok(path) => vec![("PATH".to_owned(), path.to_string_lossy().into_owned())],
        Err(_) => Vec::new(),
    }
}

/// Which agents Rush has signed in, one `rush spawn ... status` each.
pub fn accounts(run: &Runner, rush: &Path, env: &[(String, String)]) -> Accounts {
    let mut accounts = Accounts::default();
    for h in Harness::ALL {
        let signed = match run(&Invocation::new(rush, h.status_args(), env)) {
            Ok((ok, out)) => h.signed_in(ok, &out),
            Err(_) => false,
        };
        accounts.set(h, signed);
    }
    accounts
}

/// The Chat's version check: `Ok` when `rush --version` is new enough for
/// the Chat's view (`--bare`), else the text for the Chat tab.
pub fn check_version(run: &Runner, rush: &Path, env: &[(String, String)]) -> Result<(), String> {
    match run(&Invocation::new(rush, vec!["--version".into()], env)) {
        Ok((ok, out)) => rush_bin::check_output(rush, ok, &out),
        Err(e) => Err(format!("{}: {e}", rush.display())),
    }
}

/// What `rush --version` says: the version, or the text it printed when
/// that is not one.
pub fn read_version(
    run: &Runner,
    rush: &Path,
    env: &[(String, String)],
) -> Result<Version, String> {
    match run(&Invocation::new(rush, vec!["--version".into()], env)) {
        Ok((true, out)) => Version::parse(&out).ok_or(out),
        Ok((false, out)) => Err(out),
        Err(e) => Err(format!("{}: {e}", rush.display())),
    }
}

/// What the Director's account check found.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    /// The `rush` found, or why none was.
    pub rush: Result<PathBuf, String>,
    /// Its version, when it printed one.
    pub version: Option<Version>,
    /// The version is at least the Director's minimum.
    pub current: bool,
    /// Who is signed in; none until a current Rush is found.
    pub accounts: Accounts,
}

/// Find `rush`, check it is at least the Director's minimum version, then
/// ask which agents are signed in.
pub fn probe(run: &Runner) -> Probe {
    probe_with(run, find_rush())
}

/// [`probe`] for a `rush` already looked for.
pub fn probe_with(run: &Runner, rush: Result<PathBuf, String>) -> Probe {
    let none = |rush| Probe {
        rush,
        version: None,
        current: false,
        accounts: Accounts::default(),
    };
    let Ok(path) = rush.clone() else {
        return none(rush);
    };
    let env = path_env(&path);
    let Ok(version) = read_version(run, &path, &env) else {
        return none(rush);
    };
    let current = version.compare(&Version::min_director()) != std::cmp::Ordering::Less;
    let accounts = if current {
        accounts(run, &path, &env)
    } else {
        Accounts::default()
    };
    Probe {
        rush,
        version: Some(version),
        current,
        accounts,
    }
}

/// `rush session start`: a new session under `id`, bound by `env`.
/// Never `--resume`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionSpec {
    pub id: String,
    pub cwd: PathBuf,
    /// Named when one account is chosen; otherwise Rush's profile picks.
    pub agent: Option<Harness>,
    pub name: String,
    /// The first message, read from this file.
    pub prompt: Option<PathBuf>,
    /// Each becomes `--meta <value>`.
    pub meta: Vec<String>,
    /// Each becomes `--env K=V`.
    pub env: Vec<(String, String)>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
}

impl SessionSpec {
    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = ["session", "start", "--cwd"].map(str::to_owned).into();
        args.push(self.cwd.display().to_string());
        if let Some(agent) = self.agent {
            args.extend(["--agent".to_owned(), agent.id().to_owned()]);
        }
        args.extend(["--session-id".to_owned(), self.id.clone()]);
        args.extend(["--name".to_owned(), self.name.clone()]);
        if let Some(prompt) = &self.prompt {
            args.extend(["--prompt-file".to_owned(), prompt.display().to_string()]);
        }
        for meta in &self.meta {
            args.extend(["--meta".to_owned(), meta.clone()]);
        }
        for (flag, value) in [
            ("--model", &self.model),
            ("--effort", &self.effort),
            ("--permission-mode", &self.permission_mode),
        ] {
            if let Some(value) = value {
                args.extend([flag.to_owned(), value.clone()]);
            }
        }
        for (k, v) in &self.env {
            args.push("--env".to_owned());
            args.push(format!("{k}={v}"));
        }
        args.push("--json".to_owned());
        args
    }
}

/// `rush session wait <id> --until <until> --since <since> --timeout <n>s --json`.
pub fn wait_args(id: &str, until: &str, since: u64, timeout_s: u64) -> Vec<String> {
    let mut args: Vec<String> = ["session", "wait", short_id(id).as_str(), "--until", until]
        .map(str::to_owned)
        .into();
    args.extend([
        "--since".to_owned(),
        since.to_string(),
        "--timeout".to_owned(),
        format!("{timeout_s}s"),
        "--json".to_owned(),
    ]);
    args
}

/// `rush session needs <id> --json`: what the session is waiting on.
pub fn needs_args(id: &str) -> Vec<String> {
    ["session", "needs", short_id(id).as_str(), "--json"]
        .map(str::to_owned)
        .into()
}

/// `rush session answer <id> --request <request> [--deny]`.
pub fn answer_args(id: &str, request: &str, deny: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "session",
        "answer",
        short_id(id).as_str(),
        "--request",
        request,
    ]
    .map(str::to_owned)
    .into();
    if deny {
        args.push("--deny".to_owned());
    }
    args
}

/// `rush session interrupt <id>`.
pub fn interrupt_args(id: &str) -> Vec<String> {
    ["session", "interrupt", short_id(id).as_str()]
        .map(str::to_owned)
        .into()
}

/// `rush session stop <id>`. The Chat never builds this.
pub fn stop_args(id: &str) -> Vec<String> {
    ["session", "stop", short_id(id).as_str()]
        .map(str::to_owned)
        .into()
}

/// `rush session list --meta <meta> --json`.
pub fn list_args(meta: &str) -> Vec<String> {
    ["session", "list", "--meta", meta, "--json"]
        .map(str::to_owned)
        .into()
}

/// `rush session read <id> --last <n> --json`.
pub fn read_args(id: &str, last: u32) -> Vec<String> {
    [
        "session",
        "read",
        short_id(id).as_str(),
        "--last",
        last.to_string().as_str(),
        "--json",
    ]
    .map(str::to_owned)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    fn strs(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn rush_run_builders_give_each_command_line() {
        assert_eq!(
            wait_args(ID, "turn", 3, 30),
            strs(&[
                "session",
                "wait",
                "0f1e2d3c",
                "--until",
                "turn",
                "--since",
                "3",
                "--timeout",
                "30s",
                "--json"
            ])
        );
        assert_eq!(
            needs_args(ID),
            strs(&["session", "needs", "0f1e2d3c", "--json"])
        );
        assert_eq!(
            answer_args(ID, "r1", false),
            strs(&["session", "answer", "0f1e2d3c", "--request", "r1"])
        );
        assert_eq!(
            answer_args(ID, "r1", true),
            strs(&["session", "answer", "0f1e2d3c", "--request", "r1", "--deny"])
        );
        assert_eq!(
            interrupt_args(ID),
            strs(&["session", "interrupt", "0f1e2d3c"])
        );
        assert_eq!(stop_args(ID), strs(&["session", "stop", "0f1e2d3c"]));
        assert_eq!(
            list_args("studio=director"),
            strs(&["session", "list", "--meta", "studio=director", "--json"])
        );
        assert_eq!(
            read_args(ID, 80),
            strs(&["session", "read", "0f1e2d3c", "--last", "80", "--json"])
        );
    }

    #[test]
    fn rush_run_session_spec_names_model_effort_and_mode() {
        let spec = SessionSpec {
            id: ID.into(),
            cwd: "/tmp/session".into(),
            agent: Some(Harness::Claude),
            name: "Director".into(),
            prompt: Some("/tmp/first.md".into()),
            meta: vec!["studio=director".into(), "studioRun=r1".into()],
            env: vec![("H2_STUDIO".into(), "/tmp/d.sock".into())],
            model: Some("m1".into()),
            effort: Some("low".into()),
            permission_mode: Some("ask".into()),
        };
        assert_eq!(
            spec.args(),
            strs(&[
                "session",
                "start",
                "--cwd",
                "/tmp/session",
                "--agent",
                "claude",
                "--session-id",
                ID,
                "--name",
                "Director",
                "--prompt-file",
                "/tmp/first.md",
                "--meta",
                "studio=director",
                "--meta",
                "studioRun=r1",
                "--model",
                "m1",
                "--effort",
                "low",
                "--permission-mode",
                "ask",
                "--env",
                "H2_STUDIO=/tmp/d.sock",
                "--json",
            ])
        );
        let bare = SessionSpec {
            id: ID.into(),
            cwd: "/c".into(),
            name: "N".into(),
            ..Default::default()
        };
        assert_eq!(
            bare.args(),
            strs(&[
                "session",
                "start",
                "--cwd",
                "/c",
                "--session-id",
                ID,
                "--name",
                "N",
                "--json"
            ])
        );
    }

    /// A runner printing `version`, with `claude` and `codex` as signed in.
    fn recording(version: &str, signed: Accounts) -> (Runner, Arc<Mutex<Vec<Vec<String>>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        let version = version.to_owned();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            Ok(match inv.args[0].as_str() {
                "--version" => (true, version.clone()),
                "spawn" if inv.args[1] == "claude" => {
                    (true, format!("{{\"loggedIn\": {}}}", signed.claude))
                }
                "spawn" if signed.codex => (true, "Logged in using ChatGPT".into()),
                _ => (false, "Not logged in".into()),
            })
        });
        (run, log)
    }

    const NEW: &str = "rush 0.1.0-beta.47 (abc)";

    #[test]
    fn rush_run_probe_reports_no_rush_and_runs_nothing() {
        let (run, log) = recording(
            NEW,
            Accounts {
                claude: true,
                codex: true,
            },
        );
        let p = probe_with(&run, Err("no rush".into()));
        assert_eq!(p.rush, Err("no rush".into()));
        assert!(p.version.is_none() && !p.current && !p.accounts.any());
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn rush_run_probe_reports_an_old_rush_without_asking_accounts() {
        let (run, log) = recording(
            "rush 0.1.0-beta.41 (abc)",
            Accounts {
                claude: true,
                codex: true,
            },
        );
        let p = probe_with(&run, Ok("/x/rush".into()));
        assert_eq!(
            p.version.as_ref().map(Version::show).as_deref(),
            Some("0.1.0-beta.41")
        );
        assert!(!p.current && !p.accounts.any());
        assert_eq!(*log.lock().unwrap(), vec![strs(&["--version"])]);
    }

    #[test]
    fn rush_run_probe_reads_neither_one_or_both_signed_in() {
        for (claude, codex) in [(false, false), (true, false), (false, true), (true, true)] {
            let (run, log) = recording(NEW, Accounts { claude, codex });
            let p = probe_with(&run, Ok("/x/rush".into()));
            assert!(p.current, "{p:?}");
            assert_eq!((p.accounts.claude, p.accounts.codex), (claude, codex));
            assert_eq!(log.lock().unwrap().len(), 1 + Harness::ALL.len());
        }
    }
}
