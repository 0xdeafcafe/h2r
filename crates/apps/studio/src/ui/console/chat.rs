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

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dear_imgui_rs::Ui;

use super::terminal::{Program, Terminal};
use crate::app::chat_session::{self, Accounts, Harness};
use crate::app::App;
use crate::app::rush_run::{self, Invocation, Runner, system_runner};
use crate::brand::PRODUCT;
use crate::theme::Fonts;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, web_link};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::paragraph;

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
    if let Err(e) = rush_run::check_version(run, &plan.rush, &plan.env) {
        return Outcome::Failed(e);
    }
    let accounts = rush_run::accounts(run, &plan.rush, &plan.env);
    if !accounts.any() || matches!(agent, Some(Harness::Claude) if !accounts.claude)
        || matches!(agent, Some(Harness::Codex) if !accounts.codex) {
        return Outcome::SignIn(accounts);
    }
    match prepare(run, plan, agent.or_else(|| accounts.agent())) {
        Ok(()) => Outcome::Ready(plan.view()),
        Err(e) => Outcome::Failed(e),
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
    /// The `rush` to run in place of the one found on disk: the tests' and
    /// captures' fake sessions.
    rush: Option<PathBuf>,
}

impl Default for Chat {
    fn default() -> Self {
        Self::with_runner(system_runner())
    }
}

impl Chat {
    pub(super) fn with_runner(run: Runner) -> Self {
        Self { open: false, fresh: false, phase: Phase::Idle, run, sending: None, agent: None, native: Default::default(), rush: None }
    }

    /// A Chat that runs `rush` through `run` at the path `rush`, never
    /// looking for one on disk.
    #[cfg(test)]
    pub(crate) fn with_runner_at(run: Runner, rush: PathBuf) -> Self {
        Self { rush: Some(rush), ..Self::with_runner(run) }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Nothing the pane asked Rush for is still to come: no check, send or
    /// read is on its thread. The regular read is left out until it starts.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        match &self.phase {
            Phase::Idle | Phase::Checking(..) => false,
            Phase::Choose(_) | Phase::Running(..) => self.sending.is_none() && self.native.settled(),
            Phase::NoRush(_) | Phase::SignIn(..) | Phase::SigningIn(..) | Phase::Failed(_) => true,
        }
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
        app.set_chat_session(Some(chat_session::new_session_id()));
        self.fresh = true;
        self.agent = None;
        self.native = Default::default();
        self.phase = Phase::Idle;
        self.open = true;
    }

    pub fn focused(&self) -> bool {
        match &self.phase {
            // The native view has no text box: its typing is the command pane's.
            Phase::Running(_, _) if !self.native.hosted => false,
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
        let rush = match &self.rush {
            Some(rush) => rush.clone(),
            None => rush_run::find_rush()?,
        };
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
        let env = rush_run::path_env(&rush);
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

    /// Draw it over `room`.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, room: [f32; 2]) {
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
                    switch = self.native.choose(ui, app, plan, &self.run, room);
                }
            }
            Phase::Checking(..) => {
                crate::perf::keep_drawing("chat check");
                sheet(ui, room, |w| feedback::message(ui, Level::Info, "Checking your Rush sign-in", w));
            }
            Phase::NoRush(why) => {
                if no_rush(ui, why, room) {
                    next = Some(Phase::Idle);
                }
            }
            Phase::SignIn(accounts, plan) => match sign_in(ui, *accounts, room) {
                Some(Pressed::SignIn(h)) => next = Some(Phase::SigningIn(Terminal::new(plan.sign_in(h)), h)),
                Some(Pressed::Again) => next = Some(Phase::Idle),
                None => {}
            },
            Phase::SigningIn(terminal, h) => {
                let done = Button::new("console-chat-signed-in", "Done", "Checks the sign-in again");
                let mut pressed = false;
                bar::pane_tools(ui, room[0], done.natural(ui), |end| match end {
                    End::Left => bar::said(ui, &format!("Signing in to {} in Rush", h.label())),
                    End::Right => pressed = bar::centred(ui, size::BUTTON, || done.show(ui)),
                });
                terminal.draw(ui, app, fonts);
                // The sign-in ended, or the user is done: check again.
                if pressed || terminal.exited() {
                    next = Some(Phase::Idle);
                }
            }
            Phase::Running(terminal, plan) => {
                switch = self.native.draw(ui, app, plan, &self.run, self.sending.is_some(), room);
                if self.native.hosted {
                    terminal.draw(ui, app, fonts);
                } else {
                    terminal.blur();
                }
            }
            Phase::Failed(e) => {
                // A send Rush refused (`pump`) is not a Chat that did not open.
                let title = if e.starts_with("rush session send:") { "The Chat did not take the message" } else { "The Chat did not open" };
                sheet(ui, room, |w| {
                    feedback::message(ui, Level::Error, title, w);
                    paragraph(ui, e, t::LABEL, w);
                    if Button::new("console-chat-again", "Try again", "Opens the Chat again, and sends what waits").show(ui) {
                        next = Some(Phase::Idle);
                    }
                });
            }
        }
        if let Some(phase) = next {
            self.phase = phase;
        }
        app.chat_link = self.link();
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

    /// Where the pane stands, for the command pane.
    fn link(&self) -> chat_session::ChatLink {
        use chat_session::ChatLink;
        match &self.phase {
            Phase::Idle | Phase::Choose(_) => ChatLink::Unknown,
            Phase::Checking(..) => ChatLink::Checking,
            Phase::NoRush(why) => ChatLink::NoRush(why.clone()),
            Phase::SignIn(..) | Phase::SigningIn(..) => ChatLink::SignedOut,
            Phase::Running(_, plan) if self.native.waiting(plan) => ChatLink::NeedsYou,
            Phase::Running(..) => ChatLink::Ready,
            Phase::Failed(why) => ChatLink::Failed(why.clone()),
        }
    }

    /// Send what Ask AI and the like queued (`App::ask_chat`) once the
    /// session runs, one `rush session send` at a time on a thread. A
    /// failed send is said in the log and the message is kept for the next
    /// open of the Chat.
    pub(super) fn pump(&mut self, app: &mut App) {
        if let Some((message, rx)) = &self.sending {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    app.chat_send_state(message, chat_session::SendState::Sent);
                    self.sending = None;
                    self.native.refresh();
                }
                Ok(Err(e)) => {
                    app.error(format!("The Chat did not take the message: {e}"));
                    let message = message.clone();
                    app.chat_send_state(&message, chat_session::SendState::Failed(e.clone()));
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
            Ok(_) => {
                app.chat_send_state(&message, chat_session::SendState::Sending);
                self.sending = Some((message, rx));
            }
            Err(e) => {
                app.error(format!("The Chat did not take the message: {e}"));
                app.chat_send_state(&message, chat_session::SendState::Failed(e.to_string()));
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

/// What the pane says in place of a conversation, over `room`: `body`
/// draws it in the width it is given.
pub(super) fn sheet(ui: &Ui, room: [f32; 2], body: impl FnOnce(f32)) {
    scroll(ui, "##chat-sheet", room, || {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::EDGE]);
        ui.group(|| body((ui.content_region_avail()[0] - space::EDGE).clamp(1.0, 2.0 * size::FORM_W)));
        end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
    });
}

/// Neither agent is signed in: a sign-in button each, run by Rush in the
/// PTY, and Check again.
fn sign_in(ui: &Ui, accounts: Accounts, room: [f32; 2]) -> Option<Pressed> {
    let mut pressed = None;
    sheet(ui, room, |w| {
        feedback::message(ui, Level::Warning, SIGN_IN_TITLE, w);
        paragraph(ui, &format!("The Chat runs on your own Claude or Codex account, signed in through Rush, and works in {PRODUCT} for you. {PRODUCT} keeps no key."), t::LABEL, w);
        for h in Harness::ALL {
            let signed = match h {
                Harness::Claude => accounts.claude,
                Harness::Codex => accounts.codex,
            };
            let (id, words) = (format!("console-chat-sign-in-{}", h.id()), format!("Sign in to {}", h.label()));
            let does = format!("{}. Runs rush {} here", if signed { "It is signed in" } else { "It is not signed in" }, h.sign_in_args().join(" "));
            if Button::new(&id, &words, &does).show(ui) {
                pressed = Some(Pressed::SignIn(h));
            }
            ui.same_line_with_spacing(0.0, space::WORD);
        }
        if check_again().show(ui) {
            pressed = Some(Pressed::Again);
        }
    });
    pressed
}

fn check_again() -> Button<'static> {
    Button::new("console-chat-check", "Check again", "Asks Rush again").tone(Tone::Link)
}

/// No `rush`: where to get it, and Check again.
fn no_rush(ui: &Ui, why: &str, room: [f32; 2]) -> bool {
    let mut again = false;
    sheet(ui, room, |w| {
        feedback::message(ui, Level::Warning, SIGN_IN_TITLE, w);
        paragraph(ui, &format!("The Chat runs in Rush, on your own Claude or Codex account, and Rush is not installed ({why})."), t::LABEL, w);
        paragraph(ui, "Install it from its page, or with brew install 0xdeafcafe/tap/rush", t::DIM, w);
        web_link(ui, "console-chat-install", "Install Rush", chat_session::INSTALL_URL);
        ui.same_line_with_spacing(0.0, space::WORD);
        again = check_again().show(ui);
    });
    again
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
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
