//! The headset's pose server: a small HTTP listener inside the game that
//! a WebXR page in a headset browser streams head yaw and pitch to
//! (docs/extensions/game/vr-head-look.md, "The headset producer").
//!
//! `H2_HEAD_POSE=<port>` starts it on loopback: `GET /` answers the page
//! ([`PAGE`], embedded beside this module, no build step), and `POST
//! /pose` with one JSON object is a producer speaking to
//! `input::head_look` — `{yaw, pitch}` the pose (radians, the game's
//! axes; the page maps the headset's), `{dyaw, dpitch}` the head's
//! motion since the last POST (the page's form: an absolute pose every
//! frame would re-turn the body by the same window's excess each tick,
//! a motion lets the edge spend it turn by turn), `{recenter: true}` a
//! recalibration to looking straight, `{stop: true}` the producer gone.
//! The USB route is `adb reverse tcp:<port> tcp:<port>` on the headset
//! and the page at `http://localhost:<port>/` (loopback is a secure
//! context, so WebXR sessions start); a WLAN route needs the page over
//! HTTPS, which this server is not.
//!
//! `GET /eyes` is the eye stream: the presented frame as Annex-B H.264
//! ([`crate::head_eyes`], docs/extensions/game/vr-head-look.md, "The
//! eye stream"), one long-lived chunked response per connection.
//!
//! One accept thread and one reader thread per connection, plain std
//! threads as the agent server takes (`crates/extensions/agent/src/server.rs`);
//! a reader applies a pose straight to the accumulator's atomics, no game
//! thread in between — the view turns at the next present and the tick's
//! overtake lands as any producer's would. Keep-alive holds: a page
//! POSTs its pose every animation frame on one connection.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

/// The page at `GET /`, served verbatim.
const PAGE: &str = include_str!("head_pose_page.html");

/// The `/eyes` response head: H.264, chunked, never cached, the
/// connection closed at the end.
const EYES_HEAD: &str = "HTTP/1.1 200 OK\r\n\
                         content-type: video/h264\r\n\
                         transfer-encoding: chunked\r\n\
                         cache-control: no-store\r\n\
                         connection: close\r\n\r\n";

/// How long `/eyes` waits on the ring before handing back an empty
/// read: a quiet stream holds the connection open, it does not spin.
const EYES_WAIT: Duration = Duration::from_secs(5);

/// What one pose POST asks for.
#[derive(Debug, Default, Deserialize, PartialEq)]
pub struct PoseParams {
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub dyaw: Option<f32>,
    pub dpitch: Option<f32>,
    #[serde(default)]
    pub recenter: bool,
    #[serde(default)]
    pub stop: bool,
}

/// What a pose POST means; [`PoseParams::action`].
#[derive(Debug, PartialEq)]
pub enum PoseAction {
    /// The pose: player 0's head yaw and pitch.
    Pose(f32, f32),
    /// The head's motion since the last POST: what the window's edge
    /// spends turn by turn instead of re-taking one absolute excess
    /// every frame (the page's form).
    Turn(f32, f32),
    /// Looking straight is the new zero.
    Recenter,
    /// The producer is gone.
    Stop,
}

impl PoseParams {
    /// The action one POST asks for. `None` when the object is neither a
    /// pose (both angles, finite) nor one of the two one-shots.
    pub fn action(&self) -> Option<PoseAction> {
        if self.stop {
            return (self.yaw.is_none()
                && self.pitch.is_none()
                && self.dyaw.is_none()
                && self.dpitch.is_none()
                && !self.recenter)
                .then_some(PoseAction::Stop);
        }
        if self.recenter {
            return (self.yaw.is_none()
                && self.pitch.is_none()
                && self.dyaw.is_none()
                && self.dpitch.is_none())
                .then_some(PoseAction::Recenter);
        }
        if let (Some(yaw), Some(pitch)) = (self.dyaw, self.dpitch) {
            return (yaw.is_finite()
                && pitch.is_finite()
                && self.yaw.is_none()
                && self.pitch.is_none())
                .then_some(PoseAction::Turn(yaw, pitch));
        }
        match (self.yaw, self.pitch) {
            (Some(yaw), Some(pitch)) if yaw.is_finite() && pitch.is_finite() => {
                Some(PoseAction::Pose(yaw, pitch))
            }
            _ => None,
        }
    }
}

/// Applies one POST's action to the accumulator.
pub fn apply(action: PoseAction) {
    match action {
        PoseAction::Pose(yaw, pitch) => input::head_look::set(0, yaw, pitch),
        PoseAction::Turn(yaw, pitch) => input::head_look::add(yaw, pitch),
        PoseAction::Recenter => input::head_look::recenter(),
        PoseAction::Stop => input::head_look::clear(),
    }
}

/// One HTTP request off a connection: the method, the path and the body.
#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// Reads one HTTP/1.1 request (the request line, the headers, then
/// `content-length` bytes of body). `None` at EOF or a line that is not
/// one.
fn read_request(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    if length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(Request { method, path, body })
}

/// Serves one connection: the page, the pose POSTs, and `/eyes`'s
/// stream, until it closes.
fn serve(mut stream: TcpStream) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    while let Some(request) = read_request(&mut reader) {
        // The eye stream holds the connection for as long as the
        // client stays: it answers outside the request loop, which
        // ends with the connection (`connection: close`).
        if request.method == "GET" && request.path == "/eyes" {
            serve_eyes(&mut stream);
            return;
        }
        if request.method == "GET" && request.path == "/eyes-selftest" {
            let report = crate::head_eyes::selftest();
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(report.as_bytes());
            return;
        }
        let answer = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => (
                "HTTP/1.1 200 OK",
                "text/html; charset=utf-8",
                PAGE.as_bytes().to_vec(),
            ),
            ("POST", "/pose") => {
                let action = serde_json::from_slice::<PoseParams>(&request.body)
                    .ok()
                    .and_then(|params| params.action());
                match action {
                    Some(action) => {
                        apply(action);
                        ("HTTP/1.1 204 No Content", "text/plain", Vec::new())
                    }
                    None => (
                        "HTTP/1.1 400 Bad Request",
                        "text/plain",
                        b"{yaw, pitch} | {dyaw, dpitch} | {recenter: true} | {stop: true}"
                            .to_vec(),
                    ),
                }
            }
            // The page's own voice from inside the headset, where its
            // status line cannot be read: what the stream, the decoder
            // and the session did, one line to the log per transition.
            ("POST", "/report") => {
                let mut note = String::from_utf8_lossy(&request.body).into_owned();
                note.truncate(400);
                if !note.is_empty() {
                    eprintln!("head pose: page: {note}");
                }
                ("HTTP/1.1 204 No Content", "text/plain", Vec::new())
            }
            _ => ("HTTP/1.1 404 Not Found", "text/plain", Vec::new()),
        };
        let (status, kind, body) = answer;
        let head = format!(
            "{status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: keep-alive\r\n\r\n",
            body.len()
        );
        if stream.write_all(head.as_bytes()).is_err()
            || stream.write_all(&body).is_err()
            || stream.flush().is_err()
        {
            return;
        }
    }
}

/// Serves one `/eyes` connection: the encoded stream, one chunk per
/// ring entry ([`chunk`]), until the client goes away (a write error)
/// or the encoder has failed. On a build with no encoder the answer is
/// 501 and the connection closes.
/// The newest `/eyes` client's ticket; see [`serve_eyes`].
static EYES_TICKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn serve_eyes(stream: &mut TcpStream) {
    if !crate::head_eyes::available() {
        let body =
            b"this build has no eye encoder; the stream is macOS VideoToolbox only";
        let head = format!(
            "HTTP/1.1 501 Not Implemented\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        _ = stream.write_all(head.as_bytes());
        _ = stream.write_all(body);
        return;
    }
    // One viewer: the ring's drain is a single consumer, so two streams
    // would split the frames between them. The newest client takes the
    // stream and every older one ends; an adb reverse tunnel keeps a dead
    // app's connection open forever, and it would otherwise go on
    // stealing frames from the live one.
    let ticket = EYES_TICKET.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    crate::head_eyes::attach();
    let mut live = stream
        .write_all(EYES_HEAD.as_bytes())
        .and_then(|()| stream.flush())
        .is_ok();
    // The pinned key access unit first, so a client joining between key
    // frames decodes from its first chunk instead of waiting the
    // interval out.
    if live && let Some(key) = crate::head_eyes::last_key() {
        live = stream
            .write_all(&chunk(&key.bytes))
            .and_then(|()| stream.flush())
            .is_ok();
    }
    while live {
        for entry in crate::head_eyes::drain(EYES_WAIT) {
            live = stream
                .write_all(&chunk(&entry.bytes))
                .and_then(|()| stream.flush())
                .is_ok();
            if !live {
                break;
            }
        }
        // The encoder gave up: end the stream rather than leave the
        // page waiting on a tail that never comes.
        live = live
            && crate::head_eyes::available()
            && EYES_TICKET.load(std::sync::atomic::Ordering::SeqCst) == ticket;
    }
    let _ = stream.write_all(chunk_end());
    let _ = stream.flush();
    crate::head_eyes::detach();
}

/// One RFC 2616 chunk: the payload framed as
/// `<hex length>\r\n<payload>\r\n`, ready to write. `pub(crate)` for
/// `head_eyes`'s framing test.
pub(crate) fn chunk(bytes: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(bytes.len() + 18);
    framed.extend_from_slice(format!("{:x}\r\n", bytes.len()).as_bytes());
    framed.extend_from_slice(bytes);
    framed.extend_from_slice(b"\r\n");
    framed
}

/// The zero chunk that ends a chunked stream.
pub(crate) fn chunk_end() -> &'static [u8] {
    b"0\r\n\r\n"
}

/// Starts the pose server if `H2_HEAD_POSE` names a port: on loopback,
/// or on every interface with `H2_HEAD_POSE_LAN` (a headset's browser
/// over Wi-Fi, where the page is not a secure context and so no WebXR:
/// the flat preview still plays); one accept thread, one reader thread
/// per connection. Called from the head-look glue's install, which
/// boot may reach more than once: the first bind stands.
pub fn start_from_env() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(port) = std::env::var("H2_HEAD_POSE")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok().filter(|port| *port != 0))
    else {
        return;
    };
    let lan = std::env::var_os("H2_HEAD_POSE_LAN").is_some();
    let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = match TcpListener::bind((host, port)) {
        Ok(listener) => listener,
        Err(why) => {
            eprintln!("head pose: not listening on {host}:{port}: {why}");
            return;
        }
    };
    eprintln!(
        "head pose: listening on http://{host}:{port}/ (adb reverse tcp:{port} tcp:{port})"
    );
    crate::head_pose_adb::offer(port);
    thread::Builder::new()
        .name("head-pose-accept".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                _ = thread::Builder::new()
                    .name("head-pose-serve".to_owned())
                    .spawn(move || serve(stream));
            }
        })
        .map_err(|why| eprintln!("head pose: no accept thread: {why}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_post_is_a_pose_a_recenter_or_a_stop() {
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"yaw":0.2,"pitch":-0.1}"#)
                .unwrap()
                .action(),
            Some(PoseAction::Pose(0.2, -0.1))
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"dyaw":0.2,"dpitch":-0.1}"#)
                .unwrap()
                .action(),
            Some(PoseAction::Turn(0.2, -0.1)),
            "the page's form: the motion since the last POST"
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"recenter":true}"#)
                .unwrap()
                .action(),
            Some(PoseAction::Recenter)
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"stop":true}"#)
                .unwrap()
                .action(),
            Some(PoseAction::Stop)
        );
        assert_eq!(PoseParams::default().action(), None, "nothing asked");
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"yaw":0.2}"#)
                .unwrap()
                .action(),
            None,
            "a pose needs both angles"
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"stop":true,"yaw":0.2}"#)
                .unwrap()
                .action(),
            None,
            "a one-shot takes no pose"
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"dyaw":0.2,"pitch":-0.1}"#)
                .unwrap()
                .action(),
            None,
            "the two forms do not mix"
        );
        assert_eq!(
            serde_json::from_str::<PoseParams>(r#"{"yaw":0.2,"pitch":null}"#)
                .unwrap()
                .action(),
            None,
            "a null angle is no angle"
        );
    }
}
