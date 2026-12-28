//! Which Studio an MCP server works in: the one that is open, or one with
//! no window that it starts, and that ends with it.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_proto::{CallError, Client};
use serde_json::Value;

use super::copy::Folder;
use super::{Failure, Link, Told};
use crate::own::{Own, connect};

/// How long a call may say nothing at all. A slow one says what it is doing
/// every few seconds.
const QUIET: Duration = Duration::from_secs(180);

/// Which Studio to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Where {
    /// The open one, else one of its own.
    Any,
    Window,
    Headless,
}

/// The Studio it settled on with its first call. A window opened later is
/// not turned to: the edits so far are in the other.
enum Settled {
    No,
    Open(PathBuf),
    Own(Own),
    Ended,
}

pub(super) struct Reach {
    to: Where,
    socket: Option<PathBuf>,
    args: Vec<String>,
    settled: Mutex<Settled>,
}

/// The copy of the owner's level, open in a Studio of its own.
struct Copied {
    // Ends before its folder goes.
    own: Own,
    _folder: Folder,
}

/// Opens the copy `copy.start` answered.
pub(super) fn open_copy(copy: &Value) -> Result<Arc<dyn Link>, String> {
    let path = |key: &str| copy[key].as_str().map(PathBuf::from);
    let folder = Folder(path("dir").ok_or("copy.start named no folder")?);
    let mut args: Vec<OsString> = vec!["--data".into(), path("data").ok_or("copy.start named no data folder")?.into()];
    match path("shared") {
        Some(shared) => args.extend(["--disc".into(), shared.into()]),
        None => args.push("--no-disc".into()),
    }
    let mut own = Own::start(&args)?;
    own.first()?;
    Ok(Arc::new(Copied { own, _folder: folder }))
}

impl Link for Copied {
    fn call(&self, method: &str, params: Value, told: Option<Told>, patient: bool) -> Result<Value, Failure> {
        let client = self.own.connect().map_err(|_| Failure::Away("The Studio that had your copy of the level has ended, and the edits you had not offered with it. Tell the owner; restarting this server starts afresh.".into()))?;
        ask(client, method, params, told, patient)
    }
}

/// The assistants' socket of the window that listens on `ordinary`, whose
/// calls Studio holds to what an assistant may do (`studio::api::server`
/// names it).
pub(super) fn chat_socket(ordinary: &Path) -> PathBuf {
    let part = |part: Option<&std::ffi::OsStr>| part.and_then(|s| s.to_str()).map(str::to_owned);
    let stem = part(ordinary.file_stem()).unwrap_or_else(|| "studio".into());
    let name = match part(ordinary.extension()) {
        Some(ext) => format!("{stem}-chat.{ext}"),
        None => format!("{stem}-chat"),
    };
    ordinary.with_file_name(name)
}

impl Reach {
    pub(super) fn new(to: Where, socket: Option<PathBuf>, args: Vec<String>) -> Self {
        Reach { to, socket, args, settled: Mutex::new(Settled::No) }
    }

    /// A connection to the Studio this works in.
    fn open(&self) -> Result<Client, String> {
        let mut settled = self.settled.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *settled {
            Settled::Open(path) => {
                return connect(path).map_err(|_| "The Studio this worked in is closed. Its unsaved edits went with it. Tell the owner; restarting this server finds the Studio that is open then.".into());
            }
            Settled::Own(own) => {
                if let Some(status) = own.ended() {
                    return Err(format!("The Studio with no window ended ({status}), and its unsaved edits with it. Tell the owner."));
                }
                return own.connect().map_err(|e| format!("The Studio with no window does not answer: {e}"));
            }
            Settled::Ended => return Err("This server is ending.".into()),
            Settled::No => {}
        }
        if self.to != Where::Headless {
            let ordinary = self.socket.clone().unwrap_or_else(crate::default_socket);
            for path in [chat_socket(&ordinary), ordinary] {
                if let Ok(client) = connect(&path) {
                    *settled = Settled::Open(path);
                    return Ok(client);
                }
            }
            if self.to == Where::Window || self.socket.is_some() {
                return Err("Studio is not open. Ask the owner to open it, then try again.".into());
            }
        }
        let args: Vec<OsString> = self.args.iter().map(OsString::from).collect();
        let mut own = Own::start(&args)?;
        let client = own.first().map_err(|why| format!("{why} What it said is in this server's log. Its arguments come after -- in h2studio mcp."))?;
        *settled = Settled::Own(own);
        Ok(client)
    }

    /// Ends the Studio it started, if it did.
    pub(super) fn end(&self) {
        let mut settled = self.settled.lock().unwrap_or_else(|e| e.into_inner());
        // `Own` ends its child as it is dropped.
        *settled = Settled::Ended;
    }
}

impl Link for Reach {
    fn call(&self, method: &str, params: Value, told: Option<Told>, patient: bool) -> Result<Value, Failure> {
        let client = self.open().map_err(Failure::Away)?;
        ask(client, method, params, told, patient)
    }
}

/// Runs `method` over `client`.
fn ask(mut client: Client, method: &str, params: Value, mut told: Option<Told>, patient: bool) -> Result<Value, Failure> {
    let quiet = (!patient).then_some(QUIET);
    client.set_timeout(quiet).map_err(|e| Failure::Away(format!("Studio does not answer: {e}")))?;
    // Asked for even when nobody is told: a call that says what it is
    // doing is one that still runs.
    client.on_progress(move |p| {
        if let Some(told) = &mut told {
            told(&p.doing);
        }
    });
    client.call(method, params).map_err(|e| match e {
        CallError::Rpc(e) => Failure::Refused(e.code, e.message),
        e if e.is_timeout() => Failure::Away("Studio has said nothing for three minutes. It may still be working: ask context whether it answers before you try again.".into()),
        CallError::Io(e) if e.kind() == ErrorKind::BrokenPipe || e.kind() == ErrorKind::UnexpectedEof => Failure::Away("Studio closed while it worked on this. Tell the owner.".into()),
        e => Failure::Away(format!("Studio did not answer: {e}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_assistants_socket_is_beside_the_ordinary_one() {
        assert_eq!(chat_socket(Path::new("/c/studio.sock")), Path::new("/c/studio-chat.sock"));
        assert_eq!(chat_socket(Path::new("/c/mine")), Path::new("/c/mine-chat"));
    }

    #[test]
    fn a_closed_studio_is_said_in_words_and_none_is_started() {
        let nowhere = std::env::temp_dir().join(format!("h2-mcp-nowhere-{}.sock", std::process::id()));
        for to in [Where::Window, Where::Any] {
            let reach = Reach::new(to, Some(nowhere.clone()), Vec::new());
            match reach.call("tools.call", Value::Null, None, false) {
                Err(Failure::Away(words)) => assert!(words.contains("not open"), "{words}"),
                other => panic!("{other:?}"),
            }
        }
        let reach = Reach::new(Where::Any, None, Vec::new());
        reach.end();
        assert!(reach.open().is_err_and(|why| why.contains("ending")));
    }
}
