//! The Rush chat: the user's Rush session shown in the Console as the real
//! Rush view, `rush open <id> --hosted` in its own PTY with the Shell's
//! Decline backend and painting (docs/apps/studio/studio-rush-chat.md).
//!
//! Opening it makes sure Rush has the stored session (`rush session info`,
//! else `rush session start` with this window's binding) on a thread, then
//! runs the view. Closing it drops the PTY, which ends `rush open` only:
//! the session's host runs in its own process session and keeps going.
//! Nothing here builds `rush session stop`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dear_imgui_rs::Ui;

use super::terminal::{Program, Terminal};
use crate::app::{App, rush_chat};

/// One `rush` run before the view opens.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Runs an invocation: whether it exited 0, and what it printed.
pub(super) type Runner = Arc<dyn Fn(&Invocation) -> io::Result<(bool, String)> + Send + Sync>;

fn system_runner() -> Runner {
    Arc::new(|inv: &Invocation| {
        let mut cmd = std::process::Command::new(&inv.program);
        for k in rush_chat::inherited_agent_env() {
            cmd.env_remove(k);
        }
        let out = cmd
            .args(&inv.args)
            .envs(inv.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .output()?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok((out.status.success(), text.trim().to_owned()))
    })
}

/// What opening the chat does: the session, where it works, its binding.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    pub rush: PathBuf,
    pub id: String,
    /// A new chat: start it without asking Rush first.
    pub fresh: bool,
    pub cwd: PathBuf,
    /// The session's `--env` binding (`rush_chat::Binding::env`).
    pub session_env: Vec<(String, String)>,
    /// What the `rush` children themselves get (PATH with rush's folder).
    pub env: Vec<(String, String)>,
}

impl Plan {
    fn invocation(&self, args: Vec<String>) -> Invocation {
        Invocation { program: self.rush.clone(), args, env: self.env.clone() }
    }

    /// The PTY's program: the hosted view of the session.
    pub fn view(&self) -> Program {
        Program::Command {
            program: self.rush.clone(),
            args: rush_chat::open_args(&self.id),
            env: self.env.clone(),
            cwd: self.cwd.clone(),
        }
    }
}

/// Make sure Rush has the session: a stored one Rush knows is opened as it
/// is (stopped or not, `rush open` resumes it with the next message); a new
/// one, or one Rush has forgotten, is started under the same id.
pub(super) fn prepare(run: &Runner, plan: &Plan) -> Result<(), String> {
    if !plan.fresh {
        match run(&plan.invocation(rush_chat::info_args(&plan.id))) {
            Ok((true, _)) => return Ok(()),
            Ok((false, _)) => {}
            Err(e) => return Err(format!("rush session info: {e}")),
        }
    }
    let start = plan.invocation(rush_chat::start_args(&plan.id, &plan.cwd, &plan.session_env));
    match run(&start) {
        Ok((true, _)) => Ok(()),
        Ok((false, out)) => Err(format!("rush session start: {out}")),
        Err(e) => Err(format!("rush session start: {e}")),
    }
}

/// The `rush` executable: on PATH, else where Homebrew, Cargo or a user
/// install put it (a Studio opened from Finder has a short PATH).
fn find_rush() -> Result<PathBuf, String> {
    let name = format!("rush{}", std::env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".cargo/bin"));
    }
    dirs.into_iter()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
        .ok_or_else(|| "rush is not installed: no rush on PATH, in /opt/homebrew/bin or /usr/local/bin".to_owned())
}

/// PATH with rush's folder first, so rush finds its agents as the shell would.
fn path_env(rush: &Path) -> Vec<(String, String)> {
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

enum Phase {
    /// Nothing runs; opening starts the preparation.
    Idle,
    Preparing(Receiver<Result<Program, String>>),
    Running(Terminal),
    Failed(String),
}

/// The chat's view in the Console. Closed until View > Rush chat opens it.
pub(super) struct Chat {
    open: bool,
    fresh: bool,
    phase: Phase,
    run: Runner,
}

impl Default for Chat {
    fn default() -> Self {
        Self::with_runner(system_runner())
    }
}

impl Chat {
    pub(super) fn with_runner(run: Runner) -> Self {
        Self { open: false, fresh: false, phase: Phase::Idle, run }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    /// Close the view: the PTY goes, and with it the `rush open` child
    /// (`Session`'s drop). The Rush session keeps running.
    pub fn close(&mut self) {
        self.open = false;
        self.fresh = false;
        self.phase = Phase::Idle;
    }

    /// Start a new conversation: a new id, kept in the workspace, started
    /// when the view next draws. The old session is left running.
    pub fn new_chat(&mut self, app: &mut App) {
        app.set_rush_chat_session(Some(rush_chat::new_session_id()));
        self.fresh = true;
        self.phase = Phase::Idle;
        self.open = true;
    }

    pub fn focused(&self) -> bool {
        matches!(&self.phase, Phase::Running(t) if t.focused())
    }

    pub fn end_hidden_drag(&mut self, ui: &Ui) {
        if let Phase::Running(t) = &mut self.phase {
            t.end_hidden_drag(ui);
        }
    }

    fn plan(&mut self, app: &mut App) -> Result<Plan, String> {
        let rush = find_rush()?;
        let id = match app.rush_chat_session() {
            Some(id) => id.to_owned(),
            None => {
                let id = rush_chat::new_session_id();
                app.set_rush_chat_session(Some(id.clone()));
                self.fresh = true;
                id
            }
        };
        let env = path_env(&rush);
        Ok(Plan {
            rush,
            id,
            fresh: self.fresh,
            cwd: app.rush_chat_cwd(),
            session_env: app.rush_chat_binding().env(),
            env,
        })
    }

    /// Prepare the session on a thread; the view opens when it is done.
    pub(super) fn begin(&mut self, plan: Plan) {
        self.fresh = false;
        let (tx, rx) = mpsc::channel();
        let run = self.run.clone();
        let spawned = std::thread::Builder::new().name("studio-rush-chat".into()).spawn(move || {
            let _ = tx.send(prepare(&run, &plan).map(|()| plan.view()));
        });
        self.phase = match spawned {
            Ok(_) => Phase::Preparing(rx),
            Err(e) => Phase::Failed(format!("could not start a thread: {e}")),
        };
    }

    /// Take the preparation's answer, if it came.
    pub(super) fn poll(&mut self) {
        let Phase::Preparing(rx) = &self.phase else {
            return;
        };
        self.phase = match rx.try_recv() {
            Ok(Ok(program)) => Phase::Running(Terminal::new(program)),
            Ok(Err(e)) => Phase::Failed(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Phase::Failed("the Rush session check stopped".into()),
        };
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App) {
        if matches!(self.phase, Phase::Idle) {
            match self.plan(app) {
                Ok(plan) => self.begin(plan),
                Err(e) => self.phase = Phase::Failed(e),
            }
        }
        self.poll();
        match &mut self.phase {
            Phase::Idle => {}
            Phase::Preparing(_) => crate::ui::states::loading_step(ui, "Opening the Rush session"),
            Phase::Running(terminal) => terminal.draw(ui, app),
            Phase::Failed(e) => {
                let failure = crate::app::panel_state::Failure::new("The Rush chat did not open", e);
                if crate::ui::states::error_action(ui, &failure, "Try again") {
                    self.phase = Phase::Idle;
                }
            }
        }
    }

    #[cfg(test)]
    fn running(&self) -> Option<&Program> {
        match &self.phase {
            Phase::Running(t) => Some(t.program()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    fn plan(fresh: bool) -> Plan {
        Plan {
            rush: "/opt/homebrew/bin/rush".into(),
            id: ID.into(),
            fresh,
            cwd: "/repo".into(),
            session_env: vec![("H2_STUDIO".into(), "/tmp/studio.sock".into())],
            env: vec![("PATH".into(), "/opt/homebrew/bin".into())],
        }
    }

    /// A runner that records each run and answers `info` with `known`.
    fn recording(known: bool) -> (Runner, Arc<Mutex<Vec<Vec<String>>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            Ok((inv.args[1] != "info" || known, String::new()))
        });
        (run, log)
    }

    #[test]
    fn rush_chat_known_session_opens_without_a_start() {
        let (run, log) = recording(true);
        prepare(&run, &plan(false)).unwrap();
        assert_eq!(*log.lock().unwrap(), vec![rush_chat::info_args(ID)]);
    }

    #[test]
    fn rush_chat_forgotten_or_new_session_is_started_under_its_id() {
        let (run, log) = recording(false);
        prepare(&run, &plan(false)).unwrap();
        let start = rush_chat::start_args(ID, Path::new("/repo"), &plan(false).session_env);
        assert_eq!(*log.lock().unwrap(), vec![rush_chat::info_args(ID), start.clone()]);

        let (run, log) = recording(true);
        prepare(&run, &plan(true)).unwrap();
        assert_eq!(*log.lock().unwrap(), vec![start]);
    }

    #[test]
    fn rush_chat_view_is_rush_open_hosted() {
        assert_eq!(
            plan(false).view(),
            Program::Command {
                program: "/opt/homebrew/bin/rush".into(),
                args: vec!["open".into(), "0f1e2d3c".into(), "--hosted".into(), "--bare".into()],
                env: vec![("PATH".into(), "/opt/homebrew/bin".into())],
                cwd: "/repo".into(),
            }
        );
    }

    #[test]
    fn rush_chat_closing_the_dock_never_stops_the_session() {
        let (run, log) = recording(false);
        let mut chat = Chat::with_runner(run);
        chat.open();
        chat.begin(plan(false));
        let deadline = Instant::now() + Duration::from_secs(5);
        while chat.running().is_none() {
            assert!(Instant::now() < deadline, "the preparation did not finish");
            chat.poll();
            std::thread::yield_now();
        }
        assert_eq!(chat.running(), Some(&plan(false).view()));
        chat.close();
        assert!(!chat.is_open());
        assert!(chat.running().is_none());
        let runs = log.lock().unwrap();
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs.iter().all(|args| !args.iter().any(|a| a == "stop")), "{runs:?}");
    }

    #[test]
    fn rush_chat_new_chat_keeps_a_new_id_in_the_workspace() {
        let mut app = App::new();
        app.set_rush_chat_session(Some(ID.into()));
        let (run, log) = recording(true);
        let mut chat = Chat::with_runner(run);
        chat.new_chat(&mut app);
        let id = app.rush_chat_session().unwrap().to_owned();
        assert_ne!(id, ID);
        assert!(rush_chat::is_uuid(&id));
        assert!(chat.is_open() && chat.fresh);
        assert!(log.lock().unwrap().is_empty());
    }
}
