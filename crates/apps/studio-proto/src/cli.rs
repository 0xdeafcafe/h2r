//! The client: `h2 studio <call> [args]` and `h2studio call <call> [args]`
//! are this. One call per run, or a script of calls on one connection
//! (`-`), as `h2 agent` does. With an agent session's grant in the
//! environment (`$H2_STUDIO_AGENT`), every connection binds first
//! (docs/apps/studio/studio-agent.md, "Fence 3: the scope").

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_proto::{CallError, Client, RpcError};
use anyhow::{Context, Result, bail};
use cli_help::Help;
use serde_json::Value;

/// The help of `h2 studio` and `h2studio call`. The command rows are the
/// short forms ([`crate::short::FORMS`]).
pub static HELP: Help = Help {
    name: "h2 studio",
    usage: &[
        "h2 studio CALL [ARGS] [--socket PATH] [--timeout SECONDS]",
        "h2 studio - [--socket PATH]",
    ],
    summary: "Call a method of a running h2studio, the window or `h2studio --serve`.",
    commands: crate::short::FORMS,
    options: &[
        ("--socket <PATH>", "the studio's socket (default: $H2_STUDIO, else studio.sock in the cache folder)"),
        ("--timeout <SECONDS>", "how long to wait for an answer, or for the next word of what a slow call is doing; 0 waits for ever (default 120)"),
    ],
    sections: &[
        (
            "CALLS",
            &[
                ("<method> [JSON]", "a method and its JSON params, e.g. scenario.get '{\"block\":\"vehicles\",\"index\":0}'"),
                ("<short form>", "one of the commands above, which calls the method it names"),
                ("-", "read calls from stdin, one per line, on one connection"),
            ],
        ),
        (
            "ENVIRONMENT",
            &[
                ("H2_STUDIO", "the socket to use (with a grant: the agent socket)"),
                ("H2_STUDIO_AGENT", "an agent session's grant; the call binds first, and the ordinary socket is never tried"),
            ],
        ),
        (
            "OUTPUT",
            &[
                ("result", "JSON on stdout, one per line in a script"),
                ("error", "JSON on stderr and exit status 1; a script stops at its first error"),
                ("progress", "a line on stderr every 5 seconds while a slow call says what it is doing"),
            ],
        ),
    ],
    examples: &[
        "h2 studio status",
        "h2 studio methods",
        "h2 studio set vehicles:0 position [1,2,3]",
        "echo 'docs' | h2 studio -",
    ],
    see: &["docs/apps/studio/agent-api/agent-api.md"],
};

/// The help text, `prog` being how the user ran it (`h2 studio` or
/// `h2studio call`).
pub fn usage(prog: &str) -> String {
    HELP.render().replace(HELP.name, prog)
}

/// A usage error in `prog`'s words.
fn failure(prog: &str, e: anyhow::Error) -> anyhow::Error {
    anyhow::anyhow!("{}", e.to_string().replace(HELP.name, prog))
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
/// spellings, `h2 studio` and `h2studio call`, are this one function, so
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
                out.write_all(usage(prog).as_bytes())?;
                return Ok(Ok(()));
            }
            f if f.starts_with("--") => return Err(failure(prog, HELP.unknown(f))),
            _ => rest.push(a),
        }
    }
    if rest.is_empty() {
        return Err(failure(prog, HELP.error("expected a call")));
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
    c.on_progress(|p| eprintln!("h2studio: {} ({} s)", p.doing, p.seconds));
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
            "connecting to {}: is h2studio open (or `h2studio --serve`) running?",
            path.display()
        )
    })
}

fn call(c: &mut Client, m: &str, p: Value) -> Result<Result<Value, RpcError>> {
    match c.call(m, p) {
        Ok(v) => Ok(Ok(v)),
        Err(CallError::Rpc(e)) => Ok(Err(e)),
        // What a read that ran out of time says is the system's: "os error 35".
        Err(e) if e.is_timeout() => Err(anyhow::anyhow!(
            "{m}: no answer in the time --timeout gives. Studio may still be working on it, and answers the next call after it; --timeout SECONDS waits longer, 0 for ever"
        )),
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

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    #[test]
    fn the_help_speaks_in_the_programs_name() {
        let text = super::usage("h2studio call");
        assert!(text.contains("h2studio call CALL"), "{text}");
        assert!(!text.contains("h2 studio"), "{text}");
    }
}
