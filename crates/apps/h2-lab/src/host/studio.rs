//! The host's side of `h2 lab studio`: one [`Client`] on one game for as
//! long as the lab connection lasts, so a claim and the game's session
//! state stay. A line comes in and exactly one goes back: the agent
//! API's response, an empty line (a heartbeat or a notification), or
//! `{"fatal": why}` before the host gives up (docs/apps/cli/lab.md).
//!
//! The headset plugs into this machine, so the session also makes the
//! `adb reverse` route a USB headset needs when it starts the VR stream
//! ([`Usb`]).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, RpcError, code};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

use super::{Shared, player_pick, reply, run_socket};
use crate::proto;

/// Most bytes of one `vr.capture` PNG sent back.
const CAPTURE_MAX: u64 = 16 << 20;

/// Longest one `adb` command may take (its server may be starting).
const ADB_TIMEOUT: Duration = Duration::from_secs(4);

pub(super) fn serve<S: Read + Write>(
    sh: &Arc<Shared>,
    conn: &mut std::io::BufReader<S>,
    target: &str,
    pid: Option<u32>,
    act: bool,
    authorized: &impl Fn(&S) -> Result<bool>,
) -> Result<()> {
    let opened: Result<Client> = (|| {
        let sock = if target == proto::STUDIO_PLAYER {
            player_pick(sh, pid)?.path
        } else {
            run_socket(sh, target)?.0
        };
        let game = Client::connect(&sock)?;
        // Return a busy game to Studio before the link's 10-second deadline.
        game.set_timeout(Some(Duration::from_secs(9)))?;
        Ok(game)
    })();
    let mut game = match opened {
        Ok(game) => game,
        Err(e) => return reply(conn.get_mut(), Err(e)),
    };
    reply(conn.get_mut(), Ok(json!({})))?;

    let mut usb = Usb::default();
    let mut line = String::new();
    loop {
        line.clear();
        (&mut *conn)
            .take(proto::REQUEST_MAX + 1)
            .read_line(&mut line)?;
        if line.is_empty() {
            return Ok(());
        }
        ensure!(
            line.len() as u64 <= proto::REQUEST_MAX,
            "lab request too large"
        );
        let (mut answer, mut gone) = (String::new(), None);
        if authorized(conn.get_ref())? && !line.trim().is_empty() {
            match call(sh, &mut game, &mut usb, act, &line) {
                Ok(Some(response)) => answer = serde_json::to_string(&response)?,
                Ok(None) => {}
                Err(why) => gone = Some(why),
            }
        }
        // Recheck before returning potentially private results.
        if !authorized(conn.get_ref())? {
            gone = Some("the lab pairing was revoked".to_owned());
        }
        if let Some(why) = &gone {
            answer = json!({ "fatal": why }).to_string();
        }
        let w = conn.get_mut();
        writeln!(w, "{answer}")?;
        w.flush()?;
        if gone.is_some() {
            return Ok(());
        }
    }
}

/// One request line made on the game: its response, `None` for a
/// notification (which is not made), or why the session is over.
fn call(
    sh: &Shared,
    game: &mut Client,
    usb: &mut Usb,
    act: bool,
    line: &str,
) -> Result<Option<agent_proto::Response>, String> {
    use agent_proto::Response;
    let request: agent_proto::Request = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(e) => {
            return Ok(Some(Response::err(
                Value::Null,
                RpcError::new(code::PARSE, e.to_string()),
            )));
        }
    };
    let Some(id) = request.id else {
        return Ok(None);
    };
    let method = request.method.as_str();
    if let Some(why) = proto::studio_refusal(method, &request.params, act) {
        return Ok(Some(Response::err(
            id,
            RpcError::new(code::INVALID_REQUEST, why),
        )));
    }
    let result = if method == agent_proto_vr::method::VR_CAPTURE {
        capture(&sh.cfg.dir("scratch"), game, request.params)
    } else {
        game.call(method, request.params)
    };
    let result = result.map(|mut result| {
        match method {
            agent_proto::method::METHODS => callable(&mut result, act),
            agent_proto_vr::method::VR_STREAM_START => {
                usb.started(&mut result, &mut |args| adb(&sh.cfg.dir("scratch"), args))
            }
            agent_proto_vr::method::VR_STREAM_STOP => {
                usb.stopped(&mut result, &mut |args| adb(&sh.cfg.dir("scratch"), args))
            }
            _ => {}
        }
        result
    });
    match result {
        Ok(result) => Ok(Some(Response::ok(id, result))),
        Err(CallError::Rpc(e)) => Ok(Some(Response::err(id, e))),
        // The connection is still good; a late reply is skipped.
        Err(e) if e.is_timeout() => Ok(Some(Response::err(
            id,
            RpcError::new(code::TIMEOUT, format!("{method}: no answer")),
        ))),
        Err(e) => Err(format!("the game's agent connection ended: {e}")),
    }
}

/// Leaves in a `session.methods` reply only what this session will call.
fn callable(methods: &mut Value, act: bool) {
    if let Some(list) = methods.as_array_mut() {
        list.retain(|m| {
            m.as_str()
                .is_some_and(|m| proto::studio_refusal(m, &Value::Null, act).is_none())
        });
    }
}

/// Runs `adb` with these arguments: its output, or what it said on failing.
type Adb<'a> = dyn FnMut(&[&str]) -> Result<String, String> + 'a;

/// The `adb reverse` routes this session made for the VR stream. Only
/// `vr.stream.start` and `vr.stream.stop` touch them; each adds `lab_usb`,
/// a line to show, to its reply.
#[derive(Default)]
struct Usb {
    /// Ports whose route was not there before this session made it.
    owned: BTreeSet<u16>,
}

impl Usb {
    fn started(&mut self, status: &mut Value, adb: &mut Adb) {
        let port = status["port"].as_u64().and_then(|p| u16::try_from(p).ok());
        let (Some(port), Some(true)) = (port, status["on"].as_bool()) else {
            return;
        };
        let said = if status["lan"] == true {
            "LAN route: no USB mapping made".to_owned()
        } else {
            self.map(port, adb).unwrap_or_else(|why| why)
        };
        status["lab_usb"] = said.into();
    }

    fn map(&mut self, port: u16, adb: &mut Adb) -> Result<String, String> {
        let spec = format!("tcp:{port}");
        // `<serial> <headset port> <this Mac's port>`, one route a line.
        let list = adb(&["reverse", "--list"]).map_err(adb_refusal)?;
        let there = list.lines().find_map(|line| {
            let mut words = line.split_whitespace().rev();
            let (host, device) = (words.next()?, words.next()?);
            (device == spec).then(|| host.to_owned())
        });
        match there {
            Some(host) if host == spec => Ok(format!(
                "USB connected: the route for port {port} was already there"
            )),
            Some(host) => Err(format!(
                "the headset's {spec} already goes to {host}; left as it is"
            )),
            None => {
                adb(&["reverse", &spec, &spec]).map_err(adb_refusal)?;
                self.owned.insert(port);
                Ok(format!(
                    "USB connected: the headset's localhost:{port} is this game"
                ))
            }
        }
    }

    fn stopped(&mut self, status: &mut Value, adb: &mut Adb) {
        if self.owned.is_empty() || status["on"] == true {
            return;
        }
        let mut said = "USB route removed".to_owned();
        for port in std::mem::take(&mut self.owned) {
            if let Err(why) = adb(&["reverse", "--remove", &format!("tcp:{port}")]) {
                said = adb_refusal(why);
            }
        }
        status["lab_usb"] = said.into();
    }
}

/// `adb`'s own words as something to do about it.
fn adb_refusal(text: String) -> String {
    if text.contains("unauthorized") {
        "the headset has not authorised the lab Mac: accept the USB debugging prompt in the headset"
            .into()
    } else if text.contains("no devices") || text.contains("device not found") {
        "no headset on the lab Mac's USB: plug it in and turn on USB debugging".into()
    } else {
        format!("adb on the lab Mac: {text}")
    }
}

/// `adb` from the PATH, the Android SDK or Homebrew: a LaunchAgent's PATH
/// has none of them.
fn find_adb() -> Result<PathBuf, String> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(
        [
            var("ANDROID_HOME"),
            var("ANDROID_SDK_ROOT"),
            var("HOME").map(|h| h.join("Library/Android/sdk")),
        ]
        .into_iter()
        .flatten()
        .map(|sdk| sdk.join("platform-tools")),
    );
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join("adb"))
        .find(|p| p.is_file())
        .ok_or_else(|| "not found: install Android platform-tools".to_owned())
}

/// One `adb` command. Its output goes to files, not pipes: a server it
/// starts would hold a pipe open for good.
fn adb(scratch: &Path, args: &[&str]) -> Result<String, String> {
    let program = find_adb()?;
    let stem = scratch.join(format!("studio-adb-{}", live_proto::sign::random_id()));
    let (out, err) = (stem.with_extension("out"), stem.with_extension("err"));
    let result = (|| {
        fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
        let file = |path: &Path| {
            File::create(path)
                .map(Stdio::from)
                .map_err(|e| e.to_string())
        };
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(file(&out)?)
            .stderr(file(&err)?)
            .spawn()
            .map_err(|e| format!("did not run: {e}"))?;
        let deadline = Instant::now() + ADB_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer in {} s", ADB_TIMEOUT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let read = |path: &Path| fs::read_to_string(path).unwrap_or_default();
        if status.success() {
            Ok(read(&out))
        } else {
            Err(read(&err).trim().to_owned())
        }
    })();
    let _ = fs::remove_file(&out);
    let _ = fs::remove_file(&err);
    result
}

/// `vr.capture` into a file of the host's own under `scratch`, whatever
/// `out` asked, with the PNG added to the reply as `lab_png_base64` and
/// the file removed.
fn capture(scratch: &Path, game: &mut Client, mut params: Value) -> Result<Value, CallError> {
    let failed = |e: String| CallError::Rpc(RpcError::new(code::UNAVAILABLE, e));
    fs::create_dir_all(scratch).map_err(|e| failed(format!("the lab's scratch directory: {e}")))?;
    let out = scratch.join(format!(
        "studio-capture-{}.png",
        live_proto::sign::random_id()
    ));
    if params.is_null() {
        params = json!({});
    }
    params["out"] = json!(out);
    let result = game
        .call(agent_proto_vr::method::VR_CAPTURE, params)
        .and_then(|mut result| {
            let mut png = Vec::new();
            fs::File::open(&out)
                .and_then(|file| file.take(CAPTURE_MAX + 1).read_to_end(&mut png))
                .map_err(|e| failed(format!("reading the capture: {e}")))?;
            if png.len() as u64 > CAPTURE_MAX {
                return Err(failed(format!(
                    "the capture is over {} MiB; ask a smaller one (max_px, or size for wide)",
                    CAPTURE_MAX >> 20
                )));
            }
            if !result.is_object() {
                return Err(failed("vr.capture's reply is not an object".into()));
            }
            result["lab_png_base64"] = base64(&png).into();
            Ok(result)
        });
    let _ = fs::remove_file(&out);
    result
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    let mut text = live_proto::pack::to_base64(bytes)
        .replace('-', "+")
        .replace('_', "/");
    while text.len() % 4 != 0 {
        text.push('=');
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Usb, callable};

    /// `adb` with `list` as its routes; the commands asked are kept.
    fn started(usb: &mut Usb, status: Value, list: &str, asked: &mut Vec<String>) -> Value {
        let mut status = status;
        usb.started(&mut status, &mut |args| {
            asked.push(args.join(" "));
            Ok(list.to_owned())
        });
        status
    }

    fn stopped(usb: &mut Usb, asked: &mut Vec<String>) -> Value {
        let mut status = json!({"on": false});
        usb.stopped(&mut status, &mut |args| {
            asked.push(args.join(" "));
            Ok(String::new())
        });
        status
    }

    #[test]
    fn a_route_the_session_made_is_removed_on_stop() {
        let (mut usb, mut asked) = (Usb::default(), Vec::new());
        let status = started(
            &mut usb,
            json!({"on": true, "port": 8771, "lan": false}),
            "",
            &mut asked,
        );
        assert!(
            status["lab_usb"]
                .as_str()
                .unwrap()
                .starts_with("USB connected"),
            "{status}"
        );
        assert_eq!(asked, ["reverse --list", "reverse tcp:8771 tcp:8771"]);
        asked.clear();
        assert_eq!(
            stopped(&mut usb, &mut asked)["lab_usb"],
            "USB route removed"
        );
        assert_eq!(asked, ["reverse --remove tcp:8771"]);
        assert!(stopped(&mut usb, &mut asked)["lab_usb"].is_null());
    }

    #[test]
    fn a_route_already_there_and_a_lan_service_are_left_alone() {
        let (mut usb, mut asked) = (Usb::default(), Vec::new());
        let on = json!({"on": true, "port": 8771, "lan": false});
        started(&mut usb, on.clone(), "usb tcp:8771 tcp:8771\n", &mut asked);
        let other = started(&mut usb, on, "usb tcp:8771 tcp:9000\n", &mut asked);
        assert!(
            other["lab_usb"].as_str().unwrap().contains("tcp:9000"),
            "{other}"
        );
        assert_eq!(asked, ["reverse --list", "reverse --list"]);
        asked.clear();
        let lan = started(
            &mut usb,
            json!({"on": true, "port": 8771, "lan": true}),
            "",
            &mut asked,
        );
        assert_eq!(lan["lab_usb"], "LAN route: no USB mapping made");
        assert!(stopped(&mut usb, &mut asked)["lab_usb"].is_null());
        assert!(asked.is_empty(), "{asked:?}");
    }

    #[test]
    fn methods_lists_only_what_the_session_calls() {
        let all = json!([
            "session.status",
            "vr.stream.status",
            "vr.stream.start",
            "session.subscribe",
            "live.subscribe",
            "render.picture.open"
        ]);
        let mut reads = all.clone();
        callable(&mut reads, false);
        assert_eq!(reads, json!(["session.status", "vr.stream.status"]));
        let mut writes = all;
        callable(&mut writes, true);
        assert_eq!(
            writes,
            json!(["session.status", "vr.stream.status", "vr.stream.start"])
        );
    }

    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(&[0xfb, 0xef, 0xff]), "++//");
    }
}
