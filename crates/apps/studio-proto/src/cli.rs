//! The client: `h2 studio <call> [args]` and `h2-editor call <call> [args]`
//! are this. One call per run, or a script of calls on one connection
//! (`-`), as `h2 agent` does. With an agent session's grant in the
//! environment (`$H2_STUDIO_AGENT`), every connection binds first
//! (docs/apps/studio/studio-agent.md, "Fence 3: the scope").

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_proto::{CallError, Client, RpcError};
use anyhow::{Context, Result, bail};
use serde_json::Value;

/// The usage text, `prog` being how the user ran it (`h2 studio`).
pub fn usage(prog: &str) -> String {
    let mut s = format!(
        "usage:
  {prog} <call> [args] [--socket PATH] [--timeout SECONDS]
  {prog} - [--socket PATH]     calls from stdin, one per line, on one connection

Talks to a running h2-editor: the window (which listens while it is open)
or `h2-editor --serve` (headless, no window). A call is a method and JSON
params (`scenario.set '{{\"block\":\"vehicles\",\"index\":0,\"field\":\"position\",\"value\":[1,2,3]}}'`)
or a short form:
"
    );
    for (form, what) in crate::short::FORMS {
        s.push_str(&format!("  {form:<32} {what}\n"));
    }
    s.push_str(
        "
The socket is --socket, else $H2_STUDIO, else studio.sock in the cache
directory (beside the game's agent.sock). With $H2_STUDIO_AGENT set (an
agent session's grant), the call binds on the agent socket $H2_STUDIO names
and never tries the cache directory's. Results print as JSON, one per line
in scripts; an error prints to stderr and exits 1 (a script stops at its
first error). docs/apps/studio/agent-api/agent-api.md has every method.",
    );
    s
}

/// What the client takes from its environment: the socket `$H2_STUDIO`
/// names and an agent session's binding token (`$H2_STUDIO_AGENT`).
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub socket: Option<PathBuf>,
    pub grant: Option<String>,
}

impl Env {
    /// This process's environment (an empty variable counts as unset).
    pub fn from_process() -> Self {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
        Env {
            socket: var(crate::ENV).map(PathBuf::from),
            grant: var(crate::AGENT_ENV).map(|v| v.to_string_lossy().into_owned()),
        }
    }
}

/// Runs the client over `args` (everything after `h2 studio`). Both
/// spellings, `h2 studio` and `h2-editor call`, are this one function, so
/// both bind when the session environment carries a grant.
pub fn run(prog: &str, args: Vec<String>) -> Result<()> {
    let stdout = std::io::stdout();
    let stdin = std::io::stdin();
    let answered = exec(
        prog,
        args,
        &Env::from_process(),
        &mut stdout.lock(),
        &mut stdin.lock(),
    )?;
    if let Err(e) = answered {
        eprintln!("{}", serde_json::to_string_pretty(&e)?);
        std::process::exit(1);
    }
    Ok(())
}

/// [`run`] with its environment, output and script input given: results
/// go to `out`, a script's calls come from `input`. The outer error is the
/// client's own (usage, connect, I/O); the inner one is the studio's
/// answer to a call, a refused `session.bind` included.
///
/// With `env.grant`, the call goes to `--socket` or `env.socket` only (the
/// agent listener), never the cache directory's ordinary socket, and the
/// first request on the connection is `session.bind {token}`. The bind's
/// answer is not printed, and no error carries the token.
pub fn exec(
    prog: &str,
    args: Vec<String>,
    env: &Env,
    out: &mut dyn Write,
    input: &mut dyn BufRead,
) -> Result<Result<(), RpcError>> {
    let mut socket = None;
    let mut timeout = Some(Duration::from_secs(120));
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--socket" => socket = Some(PathBuf::from(it.next().context("--socket needs a path")?)),
            "--timeout" => {
                let s: f64 = it
                    .next()
                    .context("--timeout needs seconds")?
                    .parse()
                    .context("--timeout needs seconds")?;
                timeout = Duration::try_from_secs_f64(s).ok().filter(|d| !d.is_zero());
            }
            "-h" | "--help" => {
                writeln!(out, "{}", usage(prog))?;
                return Ok(Ok(()));
            }
            _ => rest.push(a),
        }
    }
    if rest.is_empty() {
        bail!("{}", usage(prog));
    }
    let path = match (socket, &env.grant) {
        (Some(p), _) => p,
        (None, Some(_)) => env.socket.clone().with_context(|| {
            format!(
                "{} is set, so {} must name the agent socket (the ordinary socket is not tried)",
                crate::AGENT_ENV,
                crate::ENV
            )
        })?,
        (None, None) => env.socket.clone().unwrap_or_else(crate::cache_socket),
    };
    let mut c = connect(&path)?;
    c.set_timeout(timeout)?;
    if let Some(token) = &env.grant
        && let Err(e) = bind(&mut c, token)?
    {
        return Ok(Err(e));
    }
    if rest[0] == "-" {
        return script(&mut c, out, input);
    }
    let (m, p) = crate::parse_call(&rest).map_err(anyhow::Error::msg)?;
    match call(&mut c, &m, p)? {
        Ok(v) => writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?,
        Err(e) => return Ok(Err(e)),
    }
    Ok(Ok(()))
}

/// Binds `c` to the agent session `token` grants (`session.bind`): its
/// answer (`{session, mode, project, window}`), or the studio's refusal,
/// after which the studio closes the connection.
pub fn bind(c: &mut Client, token: &str) -> Result<Result<Value, RpcError>> {
    call(c, crate::method::SESSION_BIND, serde_json::json!({ "token": token }))
}

/// Connects to the studio at `path` (a Unix socket only: the studio never
/// listens on TCP).
pub fn connect(path: &Path) -> Result<Client> {
    if path.to_str().is_some_and(|s| s.starts_with("tcp:")) {
        bail!(
            "the studio listens on a local Unix socket only, not {}",
            path.display()
        );
    }
    Client::connect_to(&agent_proto::Endpoint::Unix(path.to_path_buf())).with_context(|| {
        format!(
            "connecting to {}: is h2-editor open (or `h2-editor --serve`) running?",
            path.display()
        )
    })
}

fn call(c: &mut Client, m: &str, p: Value) -> Result<Result<Value, RpcError>> {
    match c.call(m, p) {
        Ok(v) => Ok(Ok(v)),
        Err(CallError::Rpc(e)) => Ok(Err(e)),
        Err(e) => Err(anyhow::anyhow!("{m}: {e}")),
    }
}

fn script(
    c: &mut Client,
    out: &mut dyn Write,
    input: &mut dyn BufRead,
) -> Result<Result<(), RpcError>> {
    for line in input.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words = crate::split(line).map_err(anyhow::Error::msg)?;
        let (m, p) = crate::parse_call(&words).map_err(anyhow::Error::msg)?;
        match call(c, &m, p)? {
            Ok(v) => writeln!(out, "{}", serde_json::to_string(&v)?)?,
            Err(e) => return Ok(Err(e)),
        }
    }
    Ok(Ok(()))
}
