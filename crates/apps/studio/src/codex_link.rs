//! Studio's link to the user's Codex account (docs/apps/studio/codex-link.md).
//!
//! Codex makes Studio's pictures: the CLI on the user's ChatGPT sign-in,
//! run by [`crate::imagegen::codex::CodexCli`]. This is the account side of
//! it, what File > New picture > Codex and `codex.*` show and do:
//!
//! - [`probe`]: `codex --version` and `codex login status`, read into a
//!   [`Status`] (installed, version, signed in, the account kind);
//! - [`CodexLink`]: the program, the model saved in Studio's settings
//!   (`<data>/studio/codex.json`, over `H2_IMAGEGEN_CODEX_MODEL`), the
//!   cached status, and the sign-in the user started (`codex login` opens
//!   the browser) and sign-out (`codex logout`);
//! - [`Linked`]: the image source that runs Codex with the link's program
//!   and model, so a model chosen in the menu is used by the next picture;
//! - [`CodexProvider`]: the same run as an `ai.*` provider (`codex`, kind
//!   image), so `ai.providers` lists it and `ai.generate` can use it.
//!
//! Studio never reads Codex's credentials: it asks the CLI who is signed
//! in and tells the CLI to sign in or out, nothing more. Tests give the
//! link a fake program; none runs a real Codex.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ai::AiError;
use crate::ai::provider::{Cost, Ctx, Kind, Media, Output, Privacy, Provider, Request};
use crate::imagegen::codex::{CodexCli, INSTALL, run};
use crate::imagegen::{GenError, GenRequest, Generated, ImageSource, Stop};

/// The environment variable that names the Codex program (default `codex`).
pub const PROGRAM_ENV: &str = "H2_CODEX";

/// A status read is this old before the window or `ai.providers` asks again.
pub const STALE: Duration = Duration::from_secs(60);

/// A sign-in left open this long is stopped.
const LOGIN_LIMIT: Duration = Duration::from_secs(600);

/// Models the picker offers besides Codex's own default.
pub const SUGGESTED_MODELS: &[&str] = &["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra"];

/// What the Codex CLI says about itself and the account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub installed: bool,
    /// `codex-cli 0.172.0`.
    pub version: Option<String>,
    pub signed_in: bool,
    /// What `codex login status` printed.
    pub said: String,
    /// The account's kind when signed in: `chatgpt`, `api_key` or `other`.
    pub account: Option<String>,
    /// How the CLI names it: `ChatGPT`.
    pub account_label: Option<String>,
    /// A failure of the check itself (not a missing program).
    pub problem: Option<String>,
}

impl Status {
    /// Installed and signed in: a picture can be asked for.
    pub fn ready(&self) -> bool {
        self.installed && self.signed_in
    }

    /// What to do next, when Codex cannot make a picture yet.
    pub fn fix(&self) -> Option<String> {
        if let Some(p) = &self.problem {
            return Some(format!("Codex did not answer: {p}. Check that `codex --version` works in a terminal."));
        }
        if !self.installed {
            return Some(format!("Codex is not installed: {INSTALL}."));
        }
        if !self.signed_in {
            return Some(
                "Codex is signed out: choose File > New picture > Codex > Sign in (it opens your browser), or run `codex login` in a terminal and sign in with ChatGPT."
                    .to_owned(),
            );
        }
        None
    }
}

/// The account kind and label in a `codex login status` line
/// (`Logged in using ChatGPT`, `Logged in using an API key`).
pub fn parse_account(said: &str) -> Option<(String, String)> {
    let line = said.lines().map(str::trim).find(|l| !l.is_empty())?;
    let lower = line.to_ascii_lowercase();
    let at = lower.find("logged in using ")?;
    let label = line[at + "logged in using ".len()..].trim().trim_end_matches('.').to_owned();
    if label.is_empty() {
        return None;
    }
    let l = label.to_ascii_lowercase();
    let kind = if l.contains("chatgpt") {
        "chatgpt"
    } else if l.contains("api key") || l.contains("api-key") {
        "api_key"
    } else {
        "other"
    };
    Some((kind.to_owned(), label))
}

/// Asks the program at `program` who it is and who is signed in. Blocks
/// for as long as the two short commands take.
pub fn probe(program: &Path) -> Status {
    let short = Duration::from_secs(30);
    let mut st = Status::default();
    match run(program, &["--version".into()], None, None, short) {
        Err(GenError::Missing(_)) => return st,
        Err(e) => {
            st.problem = Some(e.message().to_owned());
            return st;
        }
        Ok((false, _, err)) => {
            st.problem = Some(format!("`{} --version` failed: {}", program.display(), err.trim()));
            return st;
        }
        Ok((true, out, _)) => {
            st.installed = true;
            st.version = Some(out.trim().to_owned());
        }
    }
    match run(program, &["login".into(), "status".into()], None, None, short) {
        Ok((ok, out, err)) => {
            st.said = format!("{} {}", out.trim(), err.trim()).trim().to_owned();
            st.signed_in = ok && !st.said.to_ascii_lowercase().contains("not logged in");
            if st.signed_in
                && let Some((kind, label)) = parse_account(&st.said)
            {
                st.account = Some(kind);
                st.account_label = Some(label);
            }
        }
        Err(e) => st.problem = Some(e.message().to_owned()),
    }
    st
}

/// Why a link action did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError {
    /// `codex.missing`, `codex.signed_out`, `codex.busy` or `codex.failed`.
    pub kind: &'static str,
    /// What happened and what to do.
    pub message: String,
}

impl LinkError {
    fn new(kind: &'static str, message: impl Into<String>) -> LinkError {
        LinkError { kind, message: message.into() }
    }

    fn missing() -> LinkError {
        LinkError::new("codex.missing", format!("Codex is not installed: {INSTALL}."))
    }

    /// The error a status that cannot make a picture is.
    pub fn from_status(st: &Status) -> Option<LinkError> {
        let fix = st.fix()?;
        let kind = if !st.installed && st.problem.is_none() {
            "codex.missing"
        } else if st.problem.is_some() {
            "codex.failed"
        } else {
            "codex.signed_out"
        };
        Some(LinkError::new(kind, fix))
    }
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}

struct Login {
    child: Child,
    started: Instant,
}

struct Inner {
    program: PathBuf,
    /// The model saved in Studio's settings.
    model: Option<String>,
    settings: Option<PathBuf>,
    status: Option<(Status, Instant)>,
    checking: bool,
    login: Option<Login>,
    /// How the last sign-in ended, when it did not work.
    login_note: Option<String>,
    /// The image job the Test button started.
    test: Option<u64>,
}

/// The link to the Codex CLI and its account. Shared (`Arc`) by the app,
/// the image source and the provider.
pub struct CodexLink {
    inner: Mutex<Inner>,
}

impl Default for CodexLink {
    fn default() -> Self {
        // Under test the program is one that does not exist: no test runs a
        // real Codex, and a test that wants one sets a fake.
        let program = if cfg!(test) {
            PathBuf::from("/nonexistent/h2-test-codex")
        } else {
            std::env::var_os("H2_CODEX")
                .filter(|p| !p.is_empty())
                .map_or_else(|| PathBuf::from("codex"), PathBuf::from)
        };
        CodexLink::new(program)
    }
}

/// A model name Codex can be given as `--model`.
pub fn valid_model(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 80
        && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/".contains(c))
        && !m.starts_with('-')
}

impl CodexLink {
    pub fn new(program: PathBuf) -> CodexLink {
        CodexLink {
            inner: Mutex::new(Inner {
                program,
                model: None,
                settings: None,
                status: None,
                checking: false,
                login: None,
                login_note: None,
                test: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn program(&self) -> PathBuf {
        self.lock().program.clone()
    }

    /// Runs another program (tests); the cached status is dropped.
    pub fn set_program(&self, program: PathBuf) {
        let mut g = self.lock();
        g.program = program;
        g.status = None;
    }

    /// Keeps the model in `path` (`<data>/studio/codex.json`), reading it
    /// when the place changes.
    pub fn use_settings(&self, path: PathBuf) {
        let mut g = self.lock();
        if g.settings.as_ref() == Some(&path) {
            return;
        }
        g.model = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["model"].as_str().map(str::to_owned))
            .filter(|m| valid_model(m));
        g.settings = Some(path);
    }

    /// The model saved in the settings (`None`: not chosen).
    pub fn saved_model(&self) -> Option<String> {
        self.lock().model.clone()
    }

    /// The model a picture is made with: the saved one, else
    /// `H2_IMAGEGEN_CODEX_MODEL`, else Codex's own default (`None`).
    pub fn model(&self) -> Option<String> {
        self.saved_model().or_else(env_model)
    }

    /// Chooses the model (`None` or empty: Codex's default) and saves it in
    /// Studio's settings.
    pub fn set_model(&self, model: Option<&str>) -> Result<(), String> {
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        if let Some(m) = model
            && !valid_model(m)
        {
            return Err(format!(
                "model {m:?}: letters, digits and - . _ : / only, at most 80 (for example gpt-6.2-astra)"
            ));
        }
        let mut g = self.lock();
        g.model = model.map(str::to_owned);
        if let Some(path) = g.settings.clone() {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            let body = json!({"model": g.model});
            std::fs::write(&path, format!("{body}\n")).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }

    /// The last status read, with its age, without asking again.
    pub fn status_cached(&self) -> Option<(Status, Duration)> {
        self.lock().status.as_ref().map(|(s, at)| (s.clone(), at.elapsed()))
    }

    /// The status, read again when `max_age` has passed since the last read
    /// (`None`: always).
    pub fn status(&self, max_age: Option<Duration>) -> Status {
        self.reap_login();
        let program = {
            let g = self.lock();
            if let (Some(age), Some((s, at))) = (max_age, g.status.as_ref())
                && at.elapsed() < age
            {
                return s.clone();
            }
            g.program.clone()
        };
        let st = probe(&program);
        self.lock().status = Some((st.clone(), Instant::now()));
        st
    }

    /// Reads the status on a thread of its own when it is stale (the
    /// window calls this each frame the Account menu is open).
    pub fn refresh_if_stale(self: &Arc<Self>) {
        self.probe_on_thread(false);
    }

    /// Reads the status on a thread of its own however fresh the last read
    /// is (a **Check again** button); nothing while a read is running.
    pub fn refresh(self: &Arc<Self>) {
        self.probe_on_thread(true);
    }

    /// A status read started by [`Self::refresh`] or
    /// [`Self::refresh_if_stale`] is still running.
    pub fn checking(&self) -> bool {
        self.lock().checking
    }

    fn probe_on_thread(self: &Arc<Self>, force: bool) {
        self.reap_login();
        let program = {
            let mut g = self.lock();
            let fresh = !force && g.status.as_ref().is_some_and(|(_, at)| at.elapsed() < STALE);
            if fresh || g.checking {
                return;
            }
            g.checking = true;
            g.program.clone()
        };
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let st = probe(&program);
            let mut g = me.lock();
            g.status = Some((st, Instant::now()));
            g.checking = false;
        });
    }

    /// A sign-in the user started is still open.
    pub fn signing_in(&self) -> bool {
        self.reap_login();
        self.lock().login.is_some()
    }

    /// How the last sign-in ended when it did not work.
    pub fn login_note(&self) -> Option<String> {
        self.lock().login_note.clone()
    }

    /// Collects a finished sign-in (the status is read again), stops one
    /// left open too long.
    fn reap_login(&self) {
        let mut g = self.lock();
        let done = match g.login.as_mut() {
            Some(l) => match l.child.try_wait() {
                Ok(Some(s)) => Some(s.success()),
                Ok(None) if l.started.elapsed() > LOGIN_LIMIT => {
                    let _ = l.child.kill();
                    let _ = l.child.wait();
                    Some(false)
                }
                Ok(None) => None,
                Err(_) => Some(false),
            },
            None => None,
        };
        if let Some(ok) = done {
            g.login = None;
            g.status = None;
            g.login_note = (!ok).then(|| "the sign-in ended without signing in: press Sign in to try again".to_owned());
        }
    }

    /// Runs `codex login`: it opens the browser for ChatGPT's sign-in and
    /// finishes when the user does. Studio notices (the status is read
    /// again) and never sees the credentials.
    pub fn sign_in(&self) -> Result<String, LinkError> {
        self.reap_login();
        let mut g = self.lock();
        if g.login.is_some() {
            return Err(LinkError::new(
                "codex.busy",
                "Codex's sign-in is already open in your browser: finish it there, or cancel it (codex.sign_in with cancel) and start again",
            ));
        }
        let child = Command::new(&g.program)
            .arg("login")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    LinkError::missing()
                } else {
                    LinkError::new("codex.failed", format!("could not run {}: {e}", g.program.display()))
                }
            })?;
        g.login = Some(Login { child, started: Instant::now() });
        g.login_note = None;
        g.status = None;
        Ok("Codex opened your browser: sign in with ChatGPT there, then come back".to_owned())
    }

    /// Stops a sign-in that is open. Whether there was one.
    pub fn cancel_sign_in(&self) -> bool {
        let mut g = self.lock();
        match g.login.take() {
            Some(mut l) => {
                let _ = l.child.kill();
                let _ = l.child.wait();
                g.login_note = None;
                true
            }
            None => false,
        }
    }

    /// Runs `codex logout` and reads the status again.
    pub fn sign_out(&self) -> Result<Status, LinkError> {
        self.cancel_sign_in();
        let program = self.program();
        match run(&program, &["logout".into()], None, None, Duration::from_secs(30)) {
            Err(GenError::Missing(_)) => return Err(LinkError::missing()),
            Err(e) => return Err(LinkError::new("codex.failed", e.message())),
            Ok((false, out, err)) => {
                let said = format!("{} {}", out.trim(), err.trim()).to_ascii_lowercase();
                if !said.contains("not logged in") {
                    return Err(LinkError::new(
                        "codex.failed",
                        format!("`codex logout` failed: {}", format!("{} {}", out.trim(), err.trim()).trim()),
                    ));
                }
            }
            Ok((true, _, _)) => {}
        }
        Ok(self.status(None))
    }

    /// The job the Test button started.
    pub fn test_job(&self) -> Option<u64> {
        self.lock().test
    }

    pub fn set_test_job(&self, id: Option<u64>) {
        self.lock().test = id;
    }

    /// The link as the agent API and the menu show it.
    pub fn json(&self, st: &Status) -> Value {
        let saved = self.saved_model();
        let env = env_model();
        let (chosen, from) = match (&saved, &env) {
            (Some(m), _) => (Some(m.clone()), "settings"),
            (None, Some(m)) => (Some(m.clone()), "env"),
            (None, None) => (None, "default"),
        };
        json!({
            "installed": st.installed,
            "version": st.version,
            "signed_in": st.signed_in,
            "ready": st.ready(),
            "account": st.account.as_ref().map(|k| json!({"kind": k, "label": st.account_label})),
            "said": st.said,
            "signing_in": self.signing_in(),
            "sign_in_note": self.login_note(),
            "model": {"chosen": chosen, "from": from, "suggested": SUGGESTED_MODELS},
            "problem": st.problem,
            "fix": st.fix(),
            "program": self.program().display().to_string(),
        })
    }
}

fn env_model() -> Option<String> {
    std::env::var("H2_IMAGEGEN_CODEX_MODEL").ok().filter(|m| !m.is_empty())
}

/// An error of the CLI in the words the menu uses.
fn say(e: GenError) -> GenError {
    match e {
        GenError::Missing(_) => GenError::Missing(format!("Codex is not installed: {INSTALL}.")),
        GenError::Unauthenticated(m) => GenError::Unauthenticated(format!(
            "Codex is signed out: choose File > New picture > Codex > Sign in, or run `codex login` and sign in with ChatGPT ({m})"
        )),
        other => other,
    }
}

/// The image source that runs Codex with the link's program and model.
pub struct Linked(pub Arc<CodexLink>);

impl ImageSource for Linked {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn generate(&self, req: &GenRequest) -> Result<Generated, GenError> {
        self.generate_until(req, &Stop::default())
    }

    fn generate_until(&self, req: &GenRequest, stop: &Stop) -> Result<Generated, GenError> {
        let cli = CodexCli {
            program: self.0.program(),
            model: self.0.model(),
            ..CodexCli::default()
        };
        cli.generate_until(req, stop).map_err(say)
    }
}

/// Codex as an `ai.*` provider: one picture a job, on the user's ChatGPT
/// allowance (so no dollars), the prompt leaving this machine.
pub struct CodexProvider {
    pub link: Arc<CodexLink>,
}

fn ai_error(e: GenError) -> AiError {
    match e {
        GenError::Missing(m) | GenError::Unauthenticated(m) => AiError::Unauthenticated(m),
        GenError::Quota(m) => AiError::Quota(m),
        GenError::NoImage(m) | GenError::Failed(m) => AiError::Failed(m),
        GenError::Stopped => AiError::Failed("it was stopped".into()),
    }
}

impl Provider for CodexProvider {
    fn id(&self) -> &str {
        "codex"
    }

    fn kinds(&self) -> &[Kind] {
        &[Kind::Image]
    }

    fn privacy(&self) -> Privacy {
        Privacy::Cloud
    }

    fn default_model(&self) -> &str {
        "codex default"
    }

    fn estimate(&self, _req: &Request) -> Cost {
        Cost { usd: 0.0, seconds: 90.0 }
    }

    fn run(&self, req: &Request, ctx: &Ctx) -> Result<Output, AiError> {
        ctx.check()?;
        ctx.progress(0.1, "asking Codex");
        let size = match (req.params["size"][0].as_u64(), req.params["size"][1].as_u64()) {
            (Some(w), Some(h)) if (1..=4096).contains(&w) && (1..=4096).contains(&h) => Some((w as u32, h as u32)),
            _ => None,
        };
        let references = req
            .inputs
            .iter()
            .filter(|i| i.media == Media::Pixels)
            .map(|i| i.path.clone())
            .collect();
        let work_dir = ctx.dir.join("codex");
        std::fs::create_dir_all(&work_dir).map_err(|e| AiError::Failed(format!("{}: {e}", work_dir.display())))?;
        let made = Linked(Arc::clone(&self.link))
            .generate(&GenRequest { edit: None, prompt: req.prompt.clone(), references, size, work_dir })
            .map_err(ai_error)?;
        ctx.check()?;
        let name = "out-0.png";
        std::fs::copy(&made.png, ctx.dir.join(name)).map_err(|e| AiError::Failed(format!("{name}: {e}")))?;
        ctx.progress(0.9, "picture written");
        Ok(Output {
            files: vec![name.to_owned()],
            model: self.link.model().unwrap_or_else(|| "codex default".to_owned()),
            version: made.generator,
            revised_prompt: made.revised_prompt,
            usd: Some(0.0),
            licence: None,
        })
    }
}

// The tests fake a Codex binary with Unix permissions.
#[cfg(all(test, unix))]
pub(crate) mod tests;
