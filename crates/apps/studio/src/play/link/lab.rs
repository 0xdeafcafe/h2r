//! One h2-lab child per Studio link. It connects back to a local socket
//! made for it, which gives the normal agent client a stream with
//! deadlines, on Windows too, without a TCP listener.
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use agent_proto::local_socket::{self, UnixListener, UnixStream};
use agent_proto::{CallError, Client, Endpoint, RpcError, code, method};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use tempfile::NamedTempFile;

pub(super) struct Relay {
    child: Child,
    errors: NamedTempFile,
}

impl Relay {
    pub(super) fn reason(&self, error: &CallError) -> String {
        self.words().unwrap_or_else(|| error.to_string())
    }

    /// What the child had to say, if anything. Read by a handle of its own:
    /// the child's shares its place in the file with the one it was given.
    fn words(&self) -> Option<String> {
        let mut bytes = Vec::new();
        self.errors.reopen().ok()?.take(4096).read_to_end(&mut bytes).ok()?;
        let words = String::from_utf8_lossy(&bytes).trim().to_owned();
        (!words.is_empty()).then_some(words)
    }

    /// The child's connection. It makes it first of all, so a child that
    /// ends or is silent has failed to start.
    fn answer(&mut self, listener: &UnixListener, timeout: Duration) -> io::Result<UnixStream> {
        let deadline = Instant::now() + timeout;
        listener.set_nonblocking(true)?;
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false)?;
                    return Ok(stream);
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(e),
            }
            if let Some(status) = self.child.try_wait()? {
                let why = self.words().unwrap_or_else(|| format!("it ended with {status}"));
                return Err(io::Error::other(why));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "it did not start in time"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn binary() -> PathBuf {
    let name = format!("h2-lab{}", std::env::consts::EXE_SUFFIX);
    [
        std::env::current_exe().ok(),
        super::super::launch::find_h2(None),
    ]
    .into_iter()
    .flatten()
    .map(|p| p.with_file_name(&name))
    .find(|p| p.is_file())
    .unwrap_or_else(|| name.into())
}

fn command(ep: &Endpoint) -> Command {
    let Endpoint::Lab {
        host,
        target,
        pid,
        act,
    } = ep
    else {
        unreachable!()
    };
    let mut cmd = Command::new(binary());
    cmd.args(["studio", "--host", host, target]);
    if let Some(pid) = pid {
        cmd.arg("--pid").arg(pid.to_string());
    }
    // Run jobs belong to the lab. Only a player game needs opt-in.
    if target != "player" || *act {
        cmd.arg("--act");
    }
    cmd
}

pub(super) fn connect(ep: &Endpoint, timeout: Duration) -> Result<(Client, Relay), String> {
    open(timeout, |path, errors| {
        command(ep)
            .arg("--connect")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
    })
    .map_err(|e| format!("connecting to {ep} via h2-lab: {e}"))
}

/// Has `spawn` start a relay, given the socket it connects to and where its
/// errors go.
fn open(
    timeout: Duration,
    spawn: impl FnOnce(&Path, File) -> io::Result<Child>,
) -> io::Result<(Client, Relay)> {
    // A folder only this user can open, there until the relay has connected.
    let dir = tempfile::Builder::new().prefix("h2lab").tempdir()?;
    let path = dir.path().join("relay");
    let listener = local_socket::listen(&path)?;
    let errors = NamedTempFile::new()?;
    let child = spawn(&path, errors.as_file().try_clone()?)?;
    let mut relay = Relay { child, errors };
    let local = relay.answer(&listener, timeout)?;
    drop(listener);
    drop(dir);
    local.set_write_timeout(Some(timeout))?;
    let mut client = Client::from_unix_stream(local)?;
    client.set_timeout(Some(timeout))?;
    if let Err(reason) = client.call(method::STATUS, Value::Null) {
        return Err(io::Error::other(relay.reason(&reason)));
    }
    Ok((client, relay))
}

pub(super) fn capture(client: &mut Client, mut params: Value) -> Result<Value, CallError> {
    let out = params.as_object_mut().and_then(|p| p.remove("out"));
    let path = out.as_ref().and_then(Value::as_str).ok_or_else(|| {
        CallError::Rpc(RpcError::new(
            code::INVALID_PARAMS,
            "missing local capture path",
        ))
    })?;
    let mut result = client.call(agent_proto_vr::method::VR_CAPTURE, params)?;
    save(&mut result, Path::new(path)).map_err(|e| {
        CallError::Rpc(RpcError::new(
            code::UNAVAILABLE,
            format!("lab capture: {e}"),
        ))
    })?;
    Ok(result)
}

fn save(result: &mut Value, path: &Path) -> io::Result<()> {
    let encoded = result
        .as_object_mut()
        .and_then(|o| o.remove("lab_png_base64"));
    let data = encoded
        .as_ref()
        .and_then(Value::as_str)
        .filter(|s| s.len() <= (16_usize << 20).div_ceil(3) * 4)
        .ok_or_else(|| io::Error::other("missing or oversized PNG"))?;
    let png = STANDARD.decode(data).map_err(io::Error::other)?;
    if png.len() > 16 << 20 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(io::Error::other("invalid lab PNG"));
    }
    // Trust only the local destination. Replace the previous preview atomically.
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(&png)?;
    file.persist(path)?;
    result["path"] = serde_json::json!(path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn player_controls_are_opt_in() {
        for (path, act) in [
            ("player", false),
            ("player/22", false),
            ("player/22?act=1", true),
            ("0001", true),
        ] {
            let cmd = command(&Endpoint::parse(&format!("lab://lab-mac/{path}")).unwrap());
            assert_eq!(cmd.get_args().any(|s| s == "--act"), act);
        }
    }

    /// Set for a copy of this program that is to be the relay: the socket
    /// to connect to.
    const RELAY: &str = "H2_TEST_LAB_RELAY";

    /// The relay's half of the tests below, run in a process of its own.
    #[test]
    fn a_relay_that_answers_or_refuses() {
        let Some(path) = std::env::var_os(RELAY) else { return };
        if path == "refuse" {
            eprintln!("no running game");
            std::process::exit(1);
        }
        if path == "silent" {
            // Ended by the test, long before this.
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let stream = UnixStream::connect(Path::new(&path)).unwrap();
        let mut answers = stream.try_clone().unwrap();
        let mut lines = io::BufRead::lines(io::BufReader::new(stream));
        let mut answer = |result: Value| {
            let asked = lines.next().unwrap().unwrap();
            let id = serde_json::from_str::<Value>(&asked).unwrap()["id"].clone();
            writeln!(answers, "{}", json!({"jsonrpc": "2.0", "id": id, "result": result})).unwrap();
            asked
        };
        answer(json!({}));
        let asked = answer(json!({"path": "host.png", "lab_png_base64": "iVBORw0KGgo="}));
        assert!(!asked.contains("local.png"), "{asked}");
        eprintln!("the game closed");
    }

    /// Starts this program again as the relay.
    fn relay(socket: &std::ffi::OsStr, errors: File) -> io::Result<Child> {
        let (_, module) = module_path!().split_once("::").unwrap();
        Command::new(std::env::current_exe()?)
            .args(["--exact", &format!("{module}::a_relay_that_answers_or_refuses"), "--nocapture"])
            .env(RELAY, socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
    }

    #[test]
    fn handshake_and_capture_share_a_session_and_keep_paths_local() {
        let (mut c, relay) =
            open(Duration::from_secs(20), |path, errors| relay(path.as_os_str(), errors)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("local.png");
        let answer = capture(&mut c, json!({"out":out,"view":"eyes"})).unwrap();
        assert_eq!(answer, json!({"path":out}));
        assert_eq!(std::fs::read(&out).unwrap(), b"\x89PNG\r\n\x1a\n");
        assert!(save(&mut json!({"path":"evil.png"}), &out).is_err());
        // The end of the session has the relay's reason.
        let lost = c.call(method::STATUS, Value::Null).unwrap_err();
        assert!(relay.reason(&lost).contains("the game closed"));
    }

    #[test]
    fn host_refusals_reach_the_link_before_connected() {
        let err = open(Duration::from_secs(20), |_, errors| relay("refuse".as_ref(), errors)).err().unwrap();
        assert!(err.to_string().contains("no running game"), "{err}");
    }

    #[test]
    fn a_relay_that_never_connects_is_given_up_on() {
        let err = open(Duration::from_millis(50), |_, errors| relay("silent".as_ref(), errors)).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
    }
}
