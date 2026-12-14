//! Native messages and history over Rush, with a hosted view for approvals
//! and sign-in (docs/apps/studio/studio-chat.md).
//!
//! Opening it asks Rush on a thread whether Claude or Codex is signed in
//! (`rush spawn claude auth status --json`, `rush spawn codex login
//! status`). With neither, the pane is one card whose buttons run Rush's
//! sign-in in the PTY; with no `rush`, the card links its install. Signed
//! in, it makes sure Rush has the stored session (`rush session info`, else
//! `rush session start` with this window's binding and the Studio agent
//! skill as its first message), then runs the view. Closing it drops the
//! PTY, which ends `rush open` only: the session's host runs in its own
//! process session and keeps going. Nothing here builds `rush session
//! stop`, and Studio keeps no key.

mod native;

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dear_imgui_rs::Ui;

use super::terminal::{Program, Terminal};
use crate::app::chat_session::{self, Accounts, Harness};
use crate::app::App;
use crate::theme::{self, ButtonKind, Fonts};

/// One `rush` run before the view opens.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Text for the program's stdin (`rush session send`).
    pub input: Option<String>,
}

/// Runs an invocation: whether it exited 0, and what it printed.
pub(super) type Runner = Arc<dyn Fn(&Invocation) -> io::Result<(bool, String)> + Send + Sync>;

fn system_runner() -> Runner {
    Arc::new(|inv: &Invocation| {
        let mut cmd = std::process::Command::new(&inv.program);
        for k in chat_session::inherited_agent_env() {
            cmd.env_remove(k);
        }
        cmd.args(&inv.args)
            .envs(inv.env.iter().map(|(k, v)| (k, v)))
            .stdin(if inv.input.is_some() { Stdio::piped() } else { Stdio::null() })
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

/// What opening the chat does: the session, where it works, its binding.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    pub rush: PathBuf,
    pub id: String,
    /// A new chat: start it without asking Rush first.
    pub fresh: bool,
    pub cwd: PathBuf,
    /// The session's `--env` binding (`chat_session::Binding::env`).
    pub session_env: Vec<(String, String)>,
    /// What the `rush` children themselves get (PATH with rush's folder).
    pub env: Vec<(String, String)>,
    /// Where the first message is written for `--prompt-file`.
    pub prompt: PathBuf,
}

impl Plan {
    fn invocation(&self, args: Vec<String>) -> Invocation {
        Invocation { program: self.rush.clone(), args, env: self.env.clone(), input: None }
    }

    /// `rush session send`: `message` into the session.
    pub(super) fn send(&self, message: &str) -> Invocation {
        Invocation { input: Some(message.to_owned()), ..self.invocation(chat_session::send_args(&self.id)) }
    }

    /// The PTY's program: the hosted view of the session.
    pub fn view(&self) -> Program {
        self.command(chat_session::open_args(&self.id))
    }

    /// The PTY's program for a sign-in: Rush runs the agent's own.
    pub fn sign_in(&self, h: Harness) -> Program {
        self.command(h.sign_in_args())
    }

    fn command(&self, args: Vec<String>) -> Program {
        Program::Command { program: self.rush.clone(), args, env: self.env.clone(), cwd: self.cwd.clone() }
    }
}

/// Which agents Rush has signed in, one `rush spawn ... status` each.
pub(super) fn accounts(run: &Runner, plan: &Plan) -> Accounts {
    let mut accounts = Accounts::default();
    for h in Harness::ALL {
        let signed = match run(&plan.invocation(h.status_args())) {
            Ok((ok, out)) => h.signed_in(ok, &out),
            Err(_) => false,
        };
        accounts.set(h, signed);
    }
    accounts
}

/// Make sure Rush has the session: a stored one Rush knows is opened as it
/// is (stopped or not, `rush open` resumes it with the next message); a new
/// one, or one Rush has forgotten, is started under the same id on the
/// signed-in agent, its first message the Studio agent skill.
pub(super) fn prepare(run: &Runner, plan: &Plan, agent: Option<Harness>) -> Result<(), String> {
    if !plan.fresh {
        match run(&plan.invocation(chat_session::info_args(&plan.id))) {
            Ok((true, _)) => return Ok(()),
            Ok((false, _)) => {}
            Err(e) => return Err(format!("rush session info: {e}")),
        }
    }
    if let Some(dir) = plan.prompt.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&plan.prompt, chat_session::start_prompt())
        .map_err(|e| format!("{}: {e}", plan.prompt.display()))?;
    let args = chat_session::start_args(&plan.id, &plan.cwd, &plan.session_env, agent, Some(&plan.prompt));
    match run(&plan.invocation(args)) {
        Ok((true, _)) => Ok(()),
        Ok((false, out)) => Err(format!("rush session start: {out}")),
        Err(e) => Err(format!("rush session start: {e}")),
    }
}

/// What the check on the thread found.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// Signed in, the session is there: the view to run.
    Ready(Program),
    /// Neither Claude nor Codex is signed in to Rush.
    SignIn(Accounts),
    Failed(String),
}

/// The thread's work: the sign-ins, then the session.
#[cfg(test)]
pub(super) fn check(run: &Runner, plan: &Plan) -> Outcome {
    check_for(run, plan, None)
}

fn check_for(run: &Runner, plan: &Plan, agent: Option<Harness>) -> Outcome {
    // `--bare` needs a recent Rush: say so, never pass the flag to an old one.
    let version = match run(&plan.invocation(vec!["--version".into()])) {
        Ok((ok, out)) => crate::app::rush_bin::check_output(&plan.rush, ok, &out),
        Err(e) => Err(format!("{}: {e}", plan.rush.display())),
    };
    if let Err(e) = version {
        return Outcome::Failed(e);
    }
    let accounts = accounts(run, plan);
    if !accounts.any() || matches!(agent, Some(Harness::Claude) if !accounts.claude)
        || matches!(agent, Some(Harness::Codex) if !accounts.codex) {
        return Outcome::SignIn(accounts);
    }
    match prepare(run, plan, agent.or_else(|| accounts.agent())) {
        Ok(()) => Outcome::Ready(plan.view()),
        Err(e) => Outcome::Failed(e),
    }
}

/// The `rush` executable, searched in `rush_bin::search_dirs` order: the
/// one a shell on this Mac runs, not whichever install the app's PATH lists
/// first (a Studio opened from Finder has a short PATH).
pub(crate) fn find_rush() -> Result<PathBuf, String> {
    let name = format!("rush{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    crate::app::rush_bin::search_dirs(&path, home.as_deref())
        .into_iter()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
        .ok_or_else(|| "no rush in /opt/homebrew/bin, ~/.local/bin, PATH, /usr/local/bin or ~/.cargo/bin".to_owned())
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
    /// Nothing runs; opening starts the check.
    Idle,
    Choose(Plan),
    Checking(Receiver<Outcome>, Plan),
    /// No `rush`: the card with its install link.
    NoRush(String),
    /// Rush has neither agent signed in: the card.
    SignIn(Accounts, Plan),
    /// Rush's sign-in for one agent runs in the PTY.
    SigningIn(Terminal, Harness),
    Running(Terminal, Plan),
    Failed(String),
}

/// The card's title, with no rush or no sign-in alike.
pub(super) const SIGN_IN_TITLE: &str = "Sign in to Claude or Codex in Rush";

/// The chat's view in the Console. Closed until View > Chat opens it.
pub(super) struct Chat {
    open: bool,
    fresh: bool,
    phase: Phase,
    native: native::Conversation,
    agent: Option<Harness>,
    run: Runner,
    /// A `rush session send` on its thread: the message, and what it said.
    sending: Option<(String, Receiver<Result<(), String>>)>,
}

impl Default for Chat {
    fn default() -> Self {
        Self::with_runner(system_runner())
    }
}

impl Chat {
    pub(super) fn with_runner(run: Runner) -> Self {
        Self { open: false, fresh: false, phase: Phase::Idle, run, sending: None, agent: None, native: Default::default() }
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
        self.native.focused = false;
        self.phase = Phase::Idle;
    }

    /// Start a new conversation: a new id, kept in the workspace, started
    /// when the view next draws. The old session is left running.
    pub fn new_chat(&mut self, app: &mut App) {
        app.set_chat_session(Some(chat_session::new_session_id()));
        self.fresh = true;
        self.agent = None;
        self.native = Default::default();
        self.phase = Phase::Idle;
        self.open = true;
    }

    pub fn focused(&self) -> bool {
        match &self.phase {
            Phase::Running(_, _) if !self.native.hosted => self.native.focused,
            Phase::Running(t, _) | Phase::SigningIn(t, _) => t.focused(),
            _ => false,
        }
    }

    pub fn end_hidden_drag(&mut self, ui: &Ui) {
        if let Phase::Running(t, _) | Phase::SigningIn(t, _) = &mut self.phase {
            t.end_hidden_drag(ui);
        }
    }

    fn plan(&mut self, app: &mut App) -> Result<Plan, String> {
        let rush = find_rush()?;
        let id = match app.chat_session() {
            Some(id) => id.to_owned(),
            None if !app.has_chat_messages() => String::new(),
            None => {
                let id = chat_session::new_session_id();
                app.set_chat_session(Some(id.clone()));
                self.fresh = true;
                id
            }
        };
        let env = path_env(&rush);
        Ok(Plan {
            rush,
            id,
            fresh: self.fresh,
            cwd: app.chat_cwd(),
            session_env: app.chat_binding().env(),
            env,
            prompt: app.chat_prompt_path(),
        })
    }

    /// Check the sign-ins and prepare the session on a thread; the view
    /// opens when it is done.
    pub(super) fn begin(&mut self, plan: Plan) {
        let (tx, rx) = mpsc::channel();
        let run = self.run.clone();
        let theirs = plan.clone();
        let agent = self.agent;
        let spawned = std::thread::Builder::new().name("studio-chat".into()).spawn(move || {
            let _ = tx.send(check_for(&run, &theirs, agent));
        });
        self.phase = match spawned {
            Ok(_) => Phase::Checking(rx, plan),
            Err(e) => Phase::Failed(format!("could not start a thread: {e}")),
        };
    }

    /// Take the check's answer, if it came.
    pub(super) fn poll(&mut self) {
        let Phase::Checking(rx, plan) = &self.phase else {
            return;
        };
        self.phase = match rx.try_recv() {
            Ok(Outcome::Ready(program)) => {
                // Started: a later open asks Rush (`rush session info`).
                self.fresh = false;
                self.agent = None;
                self.native.refresh();
                Phase::Running(Terminal::new(program), plan.clone())
            }
            Ok(Outcome::SignIn(accounts)) => Phase::SignIn(accounts, plan.clone()),
            Ok(Outcome::Failed(e)) => Phase::Failed(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Phase::Failed("the Rush session check stopped".into()),
        };
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        if matches!(self.phase, Phase::Idle) {
            match self.plan(app) {
                Ok(plan) if plan.id.is_empty() => self.phase = Phase::Choose(plan),
                Ok(plan) => self.begin(plan),
                Err(e) => self.phase = Phase::NoRush(e),
            }
        }
        self.poll();
        let mut next = None;
        let mut switch = None;
        match &mut self.phase {
            Phase::Idle => {}
            Phase::Choose(plan) => {
                if app.has_chat_messages() {
                    next = Some(Phase::Idle);
                } else {
                    switch = self.native.choose(ui, plan, &self.run);
                }
            }
            Phase::Checking(..) => crate::ui::states::loading_step(ui, "Checking your Rush sign-in"),
            Phase::NoRush(why) => {
                if no_rush_card(ui, fonts, why) {
                    next = Some(Phase::Idle);
                }
            }
            Phase::SignIn(accounts, plan) => match sign_in_card(ui, fonts, *accounts) {
                Some(Pressed::SignIn(h)) => next = Some(Phase::SigningIn(Terminal::new(plan.sign_in(h)), h)),
                Some(Pressed::Again) => next = Some(Phase::Idle),
                None => {}
            },
            Phase::SigningIn(terminal, h) => {
                ui.text(format!("Signing in to {} in Rush.", h.label()));
                ui.same_line();
                let done = crate::ui::controls::ghost(ui, "Done", "console-chat-signed-in");
                let _font = ui.push_font(fonts.terminal);
                terminal.draw(ui, app);
                // The sign-in ended, or the user is done: check again.
                if done || terminal.exited() {
                    next = Some(Phase::Idle);
                }
            }
            Phase::Running(terminal, plan) => {
                switch = self.native.draw(ui, app, plan, &self.run, self.sending.is_some());
                if self.native.hosted {
                    let _font = ui.push_font(fonts.terminal);
                    terminal.draw(ui, app);
                } else {
                    terminal.blur();
                }
            }
            Phase::Failed(e) => {
                let failure = crate::app::panel_state::Failure::new("The Chat did not open", e);
                if crate::ui::states::error_action(ui, &failure, "Try again") {
                    next = Some(Phase::Idle);
                }
            }
        }
        if let Some(phase) = next {
            self.phase = phase;
        }
        match switch {
            Some(native::Switch::Close) => self.close(),
            Some(native::Switch::New(agent)) => {
                self.new_chat(app);
                self.agent = Some(agent);
            }
            Some(native::Switch::Resume(id)) => {
                app.set_chat_session(Some(id));
                self.native = Default::default();
                self.fresh = false;
                self.agent = None;
                self.phase = Phase::Idle;
            }
            None => {}
        }
        self.pump(app);
    }

    /// Send what Ask AI and the like queued (`App::ask_chat`) once the
    /// session runs, one `rush session send` at a time on a thread. A
    /// failed send is said in the log and the message is kept for the next
    /// open of the Chat.
    pub(super) fn pump(&mut self, app: &mut App) {
        if let Some((message, rx)) = &self.sending {
            match rx.try_recv() {
                Ok(Ok(())) => { self.sending = None; self.native.refresh(); }
                Ok(Err(e)) => {
                    app.error(format!("The Chat did not take the message: {e}"));
                    let message = message.clone();
                    self.sending = None;
                    app.requeue_chat_message(message);
                    // Not again until the Chat is opened again.
                    self.phase = Phase::Failed(format!("rush session send: {e}"));
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.sending = None,
            }
            return;
        }
        let Phase::Running(_, plan) = &self.phase else {
            return;
        };
        let Some(message) = app.next_chat_message() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let run = self.run.clone();
        let inv = plan.send(&message);
        let spawned = std::thread::Builder::new().name("studio-chat-send".into()).spawn(move || {
            let _ = tx.send(match run(&inv) {
                Ok((true, _)) => Ok(()),
                Ok((false, out)) => Err(out),
                Err(e) => Err(e.to_string()),
            });
        });
        match spawned {
            Ok(_) => self.sending = Some((message, rx)),
            Err(e) => {
                app.error(format!("The Chat did not take the message: {e}"));
                app.requeue_chat_message(message);
            }
        }
    }

    #[cfg(test)]
    fn running(&self) -> Option<&Program> {
        match &self.phase {
            Phase::Running(t, _) => Some(t.program()),
            _ => None,
        }
    }
}

/// A button the sign-in card's owner pressed.
enum Pressed {
    SignIn(Harness),
    Again,
}

/// The card's title and why, over its buttons.
fn card_head(ui: &Ui, fonts: &Fonts, why: &str) {
    ui.dummy([0.0, 8.0]);
    theme::bold_text(ui, fonts, SIGN_IN_TITLE);
    let _dim = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    ui.text_wrapped(why);
}

/// Neither agent is signed in: a sign-in button each, run by Rush in the
/// PTY, and Check again.
fn sign_in_card(ui: &Ui, fonts: &Fonts, accounts: Accounts) -> Option<Pressed> {
    card_head(
        ui,
        fonts,
        "The Chat runs on your own Claude or Codex account, signed in through Rush, and drives \
         Studio for you. Studio keeps no key.",
    );
    let mut pressed = None;
    for h in Harness::ALL {
        let signed = match h {
            Harness::Claude => accounts.claude,
            Harness::Codex => accounts.codex,
        };
        let kind = if h == Harness::Claude { ButtonKind::Primary } else { ButtonKind::Secondary };
        if theme::button(ui, &format!("Sign in to {}##console-chat-sign-in-{}", h.label(), h.id()), kind) {
            pressed = Some(Pressed::SignIn(h));
        }
        if ui.is_item_hovered() {
            let state = if signed { "signed in" } else { "not signed in" };
            ui.tooltip_text(format!("{}: {state}. Runs `rush {}` here", h.label(), h.sign_in_args().join(" ")));
        }
        ui.same_line();
    }
    if crate::ui::controls::ghost(ui, "Check again", "console-chat-check") {
        pressed = Some(Pressed::Again);
    }
    pressed
}

/// No `rush`: where to get it, and Check again.
fn no_rush_card(ui: &Ui, fonts: &Fonts, why: &str) -> bool {
    card_head(
        ui,
        fonts,
        &format!("The Chat runs in Rush, on your own Claude or Codex account, and Rush is not installed ({why})."),
    );
    ui.text_link_open_url("Install Rush", chat_session::INSTALL_URL);
    ui.same_line();
    {
        let _dim = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
        ui.text("or brew install 0xdeafcafe/tap/rush");
    }
    crate::ui::controls::ghost(ui, "Check again", "console-chat-check")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    pub(super) fn plan(fresh: bool, dir: &Path) -> Plan {
        Plan {
            rush: "/opt/homebrew/bin/rush".into(),
            id: ID.into(),
            fresh,
            cwd: "/repo".into(),
            session_env: vec![("H2_STUDIO".into(), "/tmp/studio-chat.sock".into())],
            env: vec![("PATH".into(), "/opt/homebrew/bin".into())],
            prompt: dir.join("chat/start.md"),
        }
    }

    type Log = Arc<Mutex<Vec<Vec<String>>>>;

    /// A runner that records each run, answers `info` with `known` and
    /// the sign-in checks with `signed`.
    fn recording(known: bool, signed: Accounts) -> (Runner, Log) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            if inv.args == ["--version"] {
                return Ok((true, "rush 0.1.0-beta.41 (57b303767b01)".into()));
            }
            Ok(match (inv.args[0].as_str(), inv.args[1].as_str()) {
                ("spawn", "claude") => (true, format!("{{\"loggedIn\": {}}}", signed.claude)),
                ("spawn", "codex") if signed.codex => (true, "Logged in using ChatGPT".into()),
                ("spawn", "codex") => (false, "Not logged in".into()),
                (_, "info") => (known, String::new()),
                _ => (true, String::new()),
            })
        });
        (run, log)
    }

    const BOTH: Accounts = Accounts { claude: true, codex: true };

    fn version_args() -> Vec<String> {
        vec!["--version".into()]
    }

    #[test]
    fn chat_explicit_provider_is_respected_and_never_substituted() {
        let dir = tempfile::tempdir().unwrap();
        let p = plan(true, dir.path());
        let (run, log) = recording(false, Accounts { claude: true, codex: true });
        assert!(matches!(check_for(&run, &p, Some(Harness::Codex)), Outcome::Ready(_)));
        assert!(log.lock().unwrap().last().unwrap().windows(2).any(|pair| pair == ["--agent", "codex"]));
        let signed = Accounts {claude: true, codex: false};
        let (run, _) = recording(false, signed);
        assert_eq!(check_for(&run, &p, Some(Harness::Codex)), Outcome::SignIn(signed));
    }

    #[test]
    fn chat_old_rush_is_refused_before_opening_with_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            Ok((true, "rush 0.1.0-beta.30 (abc)".into()))
        });
        let Outcome::Failed(e) = check(&run, &plan(false, dir.path())) else { panic!("an old rush must fail") };
        assert!(e.contains("0.1.0-beta.30") && e.contains("/opt/homebrew/bin/rush") && e.contains("brew upgrade rush"), "{e}");
        assert_eq!(*log.lock().unwrap(), vec![version_args()]);
    }

    fn statuses() -> Vec<Vec<String>> {
        Harness::ALL.iter().map(|h| h.status_args()).collect()
    }

    #[test]
    fn chat_known_session_opens_without_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let (run, log) = recording(true, BOTH);
        assert_eq!(check(&run, &plan(false, dir.path())), Outcome::Ready(plan(false, dir.path()).view()));
        let mut want = vec![version_args()];
        want.extend(statuses());
        want.push(chat_session::info_args(ID));
        assert_eq!(*log.lock().unwrap(), want);
        assert!(!dir.path().join("chat/start.md").exists());
    }

    #[test]
    fn chat_forgotten_or_new_session_is_started_under_its_id_with_the_skill() {
        let dir = tempfile::tempdir().unwrap();
        let p = plan(false, dir.path());
        let (run, log) = recording(false, BOTH);
        prepare(&run, &p, None).unwrap();
        let start = chat_session::start_args(ID, Path::new("/repo"), &p.session_env, None, Some(&p.prompt));
        assert_eq!(*log.lock().unwrap(), vec![chat_session::info_args(ID), start.clone()]);
        assert!(start.windows(2).any(|w| w[0] == "--prompt-file" && Path::new(&w[1]) == p.prompt));
        assert_eq!(std::fs::read_to_string(&p.prompt).unwrap(), chat_session::start_prompt());

        // Only Codex signed in: the session runs on Codex.
        let (run, log) = recording(true, Accounts { claude: false, codex: true });
        assert!(matches!(check(&run, &plan(true, dir.path())), Outcome::Ready(_)));
        let start = chat_session::start_args(ID, Path::new("/repo"), &p.session_env, Some(Harness::Codex), Some(&p.prompt));
        let mut want = vec![version_args()];
        want.extend(statuses());
        want.push(start);
        assert_eq!(*log.lock().unwrap(), want);
    }

    #[test]
    fn chat_with_no_sign_in_asks_for_one_and_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (run, log) = recording(false, Accounts::default());
        assert_eq!(check(&run, &plan(true, dir.path())), Outcome::SignIn(Accounts::default()));
        let mut want = vec![version_args()];
        want.extend(statuses());
        assert_eq!(*log.lock().unwrap(), want);
        // A sign-in button runs Rush's sign-in for that agent in the PTY.
        assert_eq!(
            plan(true, dir.path()).sign_in(Harness::Claude),
            Program::Command {
                program: "/opt/homebrew/bin/rush".into(),
                args: ["spawn", "claude", "auth", "login"].map(str::to_owned).into(),
                env: vec![("PATH".into(), "/opt/homebrew/bin".into())],
                cwd: "/repo".into(),
            }
        );
    }

    #[test]
    fn chat_view_is_rush_open_hosted() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            plan(false, dir.path()).view(),
            Program::Command {
                program: "/opt/homebrew/bin/rush".into(),
                args: vec!["open".into(), "0f1e2d3c".into(), "--hosted".into(), "--bare".into()],
                env: vec![("PATH".into(), "/opt/homebrew/bin".into())],
                cwd: "/repo".into(),
            }
        );
    }

    #[test]
    fn chat_closing_the_dock_never_stops_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let (run, log) = recording(false, BOTH);
        let mut chat = Chat::with_runner(run);
        chat.open();
        chat.begin(plan(false, dir.path()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while chat.running().is_none() {
            assert!(Instant::now() < deadline, "the check did not finish");
            chat.poll();
            std::thread::yield_now();
        }
        assert_eq!(chat.running(), Some(&plan(false, dir.path()).view()));
        chat.close();
        assert!(!chat.is_open());
        assert!(chat.running().is_none());
        let runs = log.lock().unwrap();
        assert_eq!(runs.len(), 5, "{runs:?}");
        assert!(runs.iter().all(|args| !args.iter().any(|a| a == "stop")), "{runs:?}");
    }

    #[test]
    fn chat_new_chat_keeps_a_new_id_in_the_workspace() {
        let mut app = App::new();
        app.set_chat_session(Some(ID.into()));
        let (run, log) = recording(true, BOTH);
        let mut chat = Chat::with_runner(run);
        chat.new_chat(&mut app);
        let id = app.chat_session().unwrap().to_owned();
        assert_ne!(id, ID);
        assert!(chat_session::is_uuid(&id));
        assert!(chat.is_open() && chat.fresh);
        assert!(log.lock().unwrap().is_empty());
    }
}
