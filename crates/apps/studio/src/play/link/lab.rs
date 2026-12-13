//! One h2-lab child per Studio link. The socket pair gives the normal
//! agent client a duplex stream with deadlines, without a TCP listener.
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use agent_proto::{CallError, Client, Endpoint, RpcError, code, method};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

pub(super) struct Relay {
    child: Child,
    errors: std::fs::File,
}

impl Relay {
    pub(super) fn reason(&self, error: &CallError) -> String {
        use std::os::unix::fs::FileExt;
        let mut bytes = [0; 4096];
        let len = self.errors.read_at(&mut bytes, 0).unwrap_or(0);
        let msg = String::from_utf8_lossy(&bytes[..len]);
        if msg.trim().is_empty() {
            error.to_string()
        } else {
            msg.trim().to_owned()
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
    [
        std::env::current_exe().ok(),
        super::super::launch::find_h2(None),
    ]
    .into_iter()
    .flatten()
    .map(|p| p.with_file_name("h2-lab"))
    .find(|p| p.is_file())
    .unwrap_or_else(|| "h2-lab".into())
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
    open(command(ep), timeout).map_err(|e| format!("connecting to {ep} via h2-lab: {e}"))
}

fn open(mut cmd: Command, timeout: Duration) -> io::Result<(Client, Relay)> {
    let (local, remote) = UnixStream::pair()?;
    local.set_write_timeout(Some(timeout))?;
    let mut client = Client::from_unix_stream(local)?;
    client.set_timeout(Some(timeout))?;
    let errors = tempfile::tempfile()?;
    let relay = Relay {
        child: cmd
            .stdin(Stdio::from(OwnedFd::from(remote.try_clone()?)))
            .stdout(Stdio::from(OwnedFd::from(remote)))
            .stderr(errors.try_clone()?)
            .spawn()?,
        errors,
    };
    drop(cmd); // Close our copies of the child descriptors before waiting for EOF.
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

    #[test]
    fn handshake_and_capture_share_a_session_and_keep_paths_local() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", r#"
            read -r first || exit 1
            echo '{"jsonrpc":"2.0","id":1,"result":{}}'
            read -r second || exit 1
            case "$second" in *local.png*) exit 1;; esac
            echo '{"jsonrpc":"2.0","id":2,"result":{"path":"host.png","lab_png_base64":"iVBORw0KGgo="}}'
        "#]);
        let (mut c, _relay) = open(cmd, Duration::from_secs(3)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("local.png");
        let answer = capture(&mut c, json!({"out":out,"view":"eyes"})).unwrap();
        assert_eq!(answer, json!({"path":out}));
        assert_eq!(std::fs::read(&out).unwrap(), b"\x89PNG\r\n\x1a\n");
        assert!(save(&mut json!({"path":"evil.png"}), &out).is_err());
    }

    #[test]
    fn host_refusals_reach_the_link_before_connected() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo 'no running game' >&2; exit 1"]);
        let err = open(cmd, Duration::from_secs(3)).err().unwrap();
        assert!(err.to_string().contains("no running game"), "{err}");
    }
}
