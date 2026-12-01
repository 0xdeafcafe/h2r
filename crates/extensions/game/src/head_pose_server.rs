//! The headset's pose server: a small HTTP listener inside the game that
//! a WebXR page in a headset browser streams head yaw and pitch to
//! (docs/extensions/game/vr-head-look.md, "The headset producer").
//!
//! `H2_HEAD_POSE=<port>` starts it on loopback: `GET /` answers the page
//! ([`PAGE`], embedded beside this module, no build step), and `POST
//! /pose` with one JSON object is a producer speaking to
//! `input::head_look` — `{yaw, pitch}` the pose (radians, the game's
//! axes; the page maps the headset's), `{recenter: true}` a recalibration
//! to looking straight, `{stop: true}` the producer gone. The USB route
//! is `adb reverse tcp:<port> tcp:<port>` on the headset and the page at
//! `http://localhost:<port>/` (loopback is a secure context, so WebXR
//! sessions start); a WLAN route needs the page over HTTPS, which this
//! server is not.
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

use serde::Deserialize;

/// The page at `GET /`, served verbatim.
const PAGE: &str = include_str!("head_pose_page.html");

/// What one pose POST asks for.
#[derive(Debug, Default, Deserialize, PartialEq)]
pub struct PoseParams {
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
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
            return (self.yaw.is_none() && self.pitch.is_none() && !self.recenter)
                .then_some(PoseAction::Stop);
        }
        if self.recenter {
            return (self.yaw.is_none() && self.pitch.is_none()).then_some(PoseAction::Recenter);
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

/// Serves one connection: the page, and the pose POSTs, until it closes.
fn serve(mut stream: TcpStream) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    while let Some(request) = read_request(&mut reader) {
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
                        b"{yaw, pitch} | {recenter: true} | {stop: true}".to_vec(),
                    ),
                }
            }
            _ => ("HTTP/1.1 404 Not Found", "text/plain", Vec::new()),
        };
        let (status, kind, body) = answer;
        let head = format!(
            "{status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: keep-alive\r\n\r\n",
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

/// Starts the pose server on `127.0.0.1:port` if `H2_HEAD_POSE` names a
/// port; one accept thread, one reader thread per connection. Called
/// from the head-look glue's install, which boot may reach more than
/// once: the first bind stands.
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
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(why) => {
            eprintln!("head pose: not listening on 127.0.0.1:{port}: {why}");
            return;
        }
    };
    eprintln!(
        "head pose: listening on http://127.0.0.1:{port}/ (adb reverse tcp:{port} tcp:{port})"
    );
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
            serde_json::from_str::<PoseParams>(r#"{"yaw":0.2,"pitch":null}"#)
                .unwrap()
                .action(),
            None,
            "a null angle is no angle"
        );
    }
}
