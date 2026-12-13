//! Enable VR on Studio's one game: the headset service opened in the
//! running process (`vr.stream.start`), the first USB pairing through
//! `adb reverse`, synthetic rig poses (`vr.pose.set`) and the eyes captured
//! into the Game panel (docs/apps/studio/game-view.md, "Enable VR").
//!
//! * Enable and Disable are calls on the one session; the game keeps its
//!   process and map. Disable also releases the headset's input (the game
//!   side), so a pulled cable and a click end the same way.
//! * `adb` is run on a thread: no `adb` on the PATH is a named refusal that
//!   leaves the service open for a LAN or manual route.
//! * The status is polled once a second while the service is on; a held
//!   headset pose that goes away is shown as released.
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto_vr::{VR_STREAM_PORT, VrCaptureParams, VrCaptureReply, VrHand, VrPose, VrPoseSetParams, VrRecordingInfo, VrRecordingsReply, VrReplayParams, VrReplayReply, VrReplayStatus, VrStreamStartParams, VrStreamStatus, method};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::app::App;

mod quest;
mod shot;
pub use shot::{SIZES as WIDE_SIZES, WideSettings};

const POLL_EVERY: Duration = Duration::from_secs(1);
/// A synthetic post holds the game's pose for a second; the panel names a
/// release as the headset's only after this long without one.
const SYNTHETIC_HELD: Duration = Duration::from_millis(2500);

/// What the VR section is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum VrOp {
    Enable {
        lan: bool,
    },
    Disable,
    Status,
    /// Check the apps on this computer's USB headset without pairing a game.
    CheckQuest,
    /// One synthetic rig sample: head yaw and pitch (degrees) at a position
    /// (metres), hands on or off.
    Pose {
        yaw_deg: f32,
        pitch_deg: f32,
        head: [f32; 3],
        hands: bool,
    },
    /// The eyes as a PNG: `eyes`, `left` or `right`.
    Capture(String),
    /// The stream's next frame: both eyes, into one file the next frame
    /// overwrites (the VR editor's headset pane).
    Frame,
    /// A wide shot from the head's centre eye, with these settings
    /// (`vr.capture {view: wide}`). The menu keeps its own for the next one.
    CaptureWide(WideSettings),
    /// The recordings the game holds (`vr.recordings`).
    Recordings,
    /// Feed a recording through the game's pose path (`vr.replay`).
    Replay(String),
    /// End the replay and read its aim error (`vr.replay.stop`).
    ReplayStop,
    /// An agent asked for `perf`: keep the Performance window filling for
    /// the next 30 s with no view open ([`super::vr_perf::Perf::watch`]).
    PerfWatch,
}

impl VrOp {
    /// Refuse writes before queuing them or changing local pose/replay state.
    pub(super) fn refusal(&self, lab_read_only: bool) -> Option<&'static str> {
        use VrOp::*;
        let writes = match self {
            Enable { .. } | Disable | Pose { .. } | Replay(_) | ReplayStop => true,
            Status | CheckQuest | Capture(_) | Frame | CaptureWide(_) | Recordings | PerfWatch => false,
        };
        (lab_read_only && writes).then_some(
            "read-only lab session. Pair again with Allow player controls to change the game",
        )
    }
}

/// An eye capture the panel shows.
pub struct Shot {
    pub path: PathBuf,
    pub size: [u32; 2],
    pub view: String,
    pub rgba: Vec<u8>,
    pub rev: u64,
}

/// The section's state.
#[derive(Default)]
pub struct State {
    pub status: Option<VrStreamStatus>,
    /// The last line the section shows: what happened and why.
    pub line: String,
    pub error: bool,
    /// The USB route: what `adb reverse` said.
    pub usb: String,
    pub(crate) quest: quest::Probe,
    adb: Option<Receiver<Result<String, String>>>,
    next_poll: Option<Instant>,
    synthetic_at: Option<Instant>,
    pub pose: Pose,
    pub shot: Option<Shot>,
    /// The game's saved recordings, newest first, and the one picked.
    pub recordings: Vec<VrRecordingInfo>,
    pub picked: Option<String>,
    /// The replay's last status: what `vr.replay.stop` answered.
    pub replay: Option<VrReplayStatus>,
    shots: u64,
    shot_rev: u64,
    /// The Performance view's rolling window and record
    /// ([`super::vr_perf`]).
    pub perf: super::vr_perf::Perf,
    /// The wide shot's settings, read from disk on first use ([`State::wide`]).
    wide: WideSettings,
    wide_loaded: bool,
    wide_dirty: bool,
    /// The pose was held last poll.
    was_held: bool,
    pending: Option<&'static str>,
}

/// The synthetic rig the controls drive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub head: [f32; 3],
    pub hands: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            head: [0.0, 1.6, 0.0],
            hands: true,
        }
    }
}

impl State {
    /// Forget the old connection, including its last preview. Capture names
    /// and the GPU texture cache both outlive a game, as do the lens settings.
    pub(super) fn new_session(&mut self) {
        self.perf.stop_recording();
        *self = Self {
            shots: self.shots,
            shot_rev: self.shot_rev,
            wide: self.wide,
            wide_loaded: self.wide_loaded,
            wide_dirty: self.wide_dirty,
            ..Self::default()
        };
    }

    pub fn on(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.on)
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// For `game.status` and `game.vr {op: status}`.
    pub fn view(&self) -> Value {
        json!({
            "on": self.on(),
            "status": self.status,
            "line": self.line,
            "error": self.error,
            "usb": self.usb,
            "quest": self.quest.view(),
            "busy": self.busy(),
            "pose": {
                "yaw_deg": self.pose.yaw_deg,
                "pitch_deg": self.pose.pitch_deg,
                "head": self.pose.head,
                "hands": self.pose.hands,
            },
            "recordings": self.recordings,
            "picked": self.picked,
            "replay": self.replay,
            "perf": self.perf.view(),
            "shot": self.shot.as_ref().map(|s| json!({"path": s.path, "size": s.size, "view": s.view})),
        })
    }

    fn say(&mut self, line: impl Into<String>, error: bool) {
        self.line = line.into();
        self.error = error;
    }
}

/// The quaternion `[x, y, z, w]` for a yaw (+ turns left) then a pitch.
pub fn head_quat(yaw_deg: f32, pitch_deg: f32) -> [f32; 4] {
    let (hy, hp) = (yaw_deg.to_radians() * 0.5, pitch_deg.to_radians() * 0.5);
    let (qy, qx) = (
        [0.0, hy.sin(), 0.0, hy.cos()],
        [hp.sin(), 0.0, 0.0, hp.cos()],
    );
    let [ax, ay, az, aw] = qy;
    let [bx, by, bz, bw] = qx;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// The `vr.pose.set` a synthetic pose is.
pub fn pose_params(p: Pose) -> VrPoseSetParams {
    let at = |x: f32| VrPose {
        q: [0.0, 0.0, 0.0, 1.0],
        p: [p.head[0] + x, p.head[1] - 0.4, p.head[2] - 0.3],
    };
    let hand = |x: f32| VrHand {
        grip: at(x),
        aim: at(x),
        v: [0.0; 3],
        w: [0.0; 3],
        ok: 3,
    };
    VrPoseSetParams {
        head: Some(VrPose {
            q: head_quat(p.yaw_deg, p.pitch_deg),
            p: p.head,
        }),
        hands: p.hands.then(|| [hand(-0.2), hand(0.2)]),
        ..Default::default()
    }
}

/// `adb` on the PATH, or why not.
pub fn find_adb() -> Result<PathBuf, String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("adb"))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "adb is not on the PATH: install Android platform-tools to pair a headset over USB (or enable with the LAN route)".into()
        })
}

/// `adb reverse tcp:<port> tcp:<port>` (or its removal), as the one line the
/// panel shows. Named refusals for no adb, no device and no authorisation.
pub fn adb_reverse(port: u16, remove: bool) -> Result<String, String> {
    let adb = find_adb()?;
    let spec = format!("tcp:{port}");
    let mut cmd = Command::new(adb);
    if remove {
        cmd.args(["reverse", "--remove", &spec]);
    } else {
        cmd.args(["reverse", &spec, &spec]);
    }
    let out = cmd.output().map_err(|e| format!("adb did not run: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if out.status.success() {
        return Ok(if remove {
            "USB route removed".into()
        } else {
            format!("USB connected: the headset's localhost:{port} is this game")
        });
    }
    Err(if text.contains("unauthorized") {
        "the headset has not authorised this Mac: accept the USB debugging prompt in the headset"
            .into()
    } else if text.contains("no devices") || text.contains("not found") {
        "no headset on USB: plug it in and turn on USB debugging".into()
    } else if text.contains("Address already in use") || text.contains("already") {
        format!("port {port} is already mapped on the headset by another host")
    } else {
        format!("adb reverse failed: {text}")
    })
}

impl Play {
    pub(crate) fn over_lab(&self) -> bool {
        matches!(self.endpoint(), Some(agent_proto::Endpoint::Lab { .. }))
    }

    pub(crate) fn lab_read_only(&self) -> bool {
        matches!(self.endpoint(), Some(agent_proto::Endpoint::Lab { target, act: false, .. }) if target == "player")
    }

    fn vr_blocked(&self, name: &str) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        self.require_method(name).err()
    }

    /// One `game.vr` operation.
    pub(super) fn vr_request(&mut self, app: &mut App, op: VrOp) {
        if let Some(why) = op.refusal(self.lab_read_only()) {
            self.vr.say(format!("VR: {why}"), true);
            return;
        }
        let (name, params, what) = match op {
            VrOp::CheckQuest => {
                if !self.over_lab() {
                    self.vr.quest.start();
                }
                return;
            }
            VrOp::Status => (method::VR_STREAM_STATUS, Value::Null, "status"),
            VrOp::Enable { lan } => (
                method::VR_STREAM_START,
                json!(VrStreamStartParams { port: None, lan }),
                "enable",
            ),
            VrOp::Disable => (method::VR_STREAM_STOP, Value::Null, "disable"),
            VrOp::Pose {
                yaw_deg,
                pitch_deg,
                head,
                hands,
            } => {
                self.vr.pose = Pose {
                    yaw_deg,
                    pitch_deg,
                    head,
                    hands,
                };
                self.vr.synthetic_at = Some(Instant::now());
                (
                    method::VR_POSE_SET,
                    json!(pose_params(self.vr.pose)),
                    "pose",
                )
            }
            VrOp::PerfWatch => {
                self.vr.perf.watch(Instant::now());
                return;
            }
            VrOp::Recordings => (method::VR_RECORDINGS, Value::Null, "recordings"),
            VrOp::Replay(file) => {
                self.vr.picked = Some(file.clone());
                (
                    method::VR_REPLAY,
                    json!(VrReplayParams {
                        file,
                        ..Default::default()
                    }),
                    "replay",
                )
            }
            VrOp::ReplayStop => (method::VR_REPLAY_STOP, Value::Null, "replay-stop"),
            VrOp::Frame => {
                let out = std::env::temp_dir().join(format!("studio-vr-{}-stream.png", std::process::id()));
                (
                    method::VR_CAPTURE,
                    json!(VrCaptureParams {
                        view: "eyes".into(),
                        out: Some(out.display().to_string()),
                        // Limit only the remote monitor. The headset and explicit captures keep their size.
                        max_px: self.over_lab().then_some(1280),
                        ..VrCaptureParams::default()
                    }),
                    "frame",
                )
            }
            VrOp::Capture(view) => {
                self.vr.shots += 1;
                let out = std::env::temp_dir().join(format!(
                    "studio-vr-{}-{}.png",
                    std::process::id(),
                    self.vr.shots
                ));
                (
                    method::VR_CAPTURE,
                    json!(VrCaptureParams {
                        view,
                        out: Some(out.display().to_string()),
                        ..Default::default()
                    }),
                    "capture",
                )
            }
            VrOp::CaptureWide(settings) => {
                self.vr.shots += 1;
                let out = std::env::temp_dir().join(format!(
                    "studio-vr-wide-{}-{}.png",
                    std::process::id(),
                    self.vr.shots
                ));
                (
                    method::VR_CAPTURE,
                    json!(settings.params(&out)),
                    "capture",
                )
            }
        };
        if let Some(why) = self.vr_blocked(name) {
            self.vr.say(format!("VR: {why}"), true);
            // The stream's own frames and polls say it on the workspace's
            // state line only, not in the status bar too.
            if !matches!(what, "frame" | "poll") {
                app.error(format!("VR: {why}"));
            }
            return;
        }
        self.vr.pending = Some(what);
        self.call(name, params, Purpose::Vr(what));
    }

    /// Polls the service while it is on, reads the USB route's answer and
    /// forgets everything when the session is gone.
    pub(super) fn vr_tick(&mut self, now: Instant) {
        self.vr.quest.tick(now);
        if !self.is_paired() {
            if self.vr.status.take().is_some() {
                self.vr.say(
                    "The game session ended: the headset service went with it",
                    true,
                );
            }
            self.vr.was_held = false;
            self.vr.pending = None;
            self.vr.adb = None;
            self.vr.usb.clear();
            self.vr.perf.stop_recording();
            return;
        }
        if let Some(rx) = &self.vr.adb
            && let Ok(result) = rx.try_recv()
        {
            self.vr.adb = None;
            match result {
                Ok(line) => self.vr.usb = line,
                Err(why) => self.vr.usb = format!("USB: {why}"),
            }
        }
        let due = self.vr.next_poll.is_none_or(|t| now >= t);
        let wants =
            self.vr.on() || ((self.over_lab() || self.vr.status.is_none()) && self.has_method(method::VR_STREAM_STATUS));
        if due && wants && self.vr.pending.is_none() {
            // Half a second with the Performance view open (or a record
            // running), else once a second.
            let every = if self.vr.perf.wants_fast(now) { super::vr_perf::OPEN_POLL } else { POLL_EVERY };
            self.vr.next_poll = Some(now + every);
            self.vr.pending = Some("poll");
            self.call(method::VR_STREAM_STATUS, Value::Null, Purpose::Vr("poll"));
        }
    }

    /// The game's answer to a VR call.
    pub(super) fn vr_answer(
        &mut self,
        app: &mut App,
        what: &'static str,
        result: Result<Value, RpcError>,
    ) {
        self.vr.pending = None;
        let reply = match result {
            Ok(v) => v,
            Err(e) => {
                let why = format!("VR {what}: {}", e.message);
                if !matches!(what, "frame" | "poll") {
                    app.error(why.clone());
                }
                self.vr.say(why, true);
                return;
            }
        };
        match what {
            "status" | "poll" | "enable" | "disable" => {
                let mut reply = reply;
                let lab_usb = reply.as_object_mut().and_then(|o| o.remove("lab_usb"));
                let Ok(status) = serde_json::from_value::<VrStreamStatus>(reply) else {
                    self.vr
                        .say(format!("VR {what}: the game's answer does not read"), true);
                    return;
                };
                let held = status.pose_held;
                let synthetic = self
                    .vr
                    .synthetic_at
                    .is_some_and(|t| t.elapsed() < SYNTHETIC_HELD);
                if self.vr.was_held && !held && status.on && !synthetic {
                    self.vr.say(
                        "Headset input released: the cable or the headset went away",
                        true,
                    );
                }
                self.vr.was_held = held && !synthetic;
                match what {
                    "enable" if status.on => {
                        let port = status.port.unwrap_or(VR_STREAM_PORT);
                        self.vr.say(
                            format!("VR on, port {port}, process {} (no restart)", status.pid),
                            false,
                        );
                        if self.over_lab() {
                            self.vr.adb = None;
                            self.vr.usb = lab_usb.as_ref().and_then(Value::as_str).unwrap_or_default().into();
                        } else if status.lan {
                            self.vr.usb = "LAN route: no USB mapping made".into();
                        } else {
                            self.vr.usb = "USB: mapping...".into();
                            let (tx, rx) = channel();
                            self.vr.adb = Some(rx);
                            std::thread::spawn(move || _ = tx.send(adb_reverse(port, false)));
                        }
                    }
                    "disable" => {
                        self.vr
                            .say("VR off: the headset's input is released", false);
                        let port = self
                            .vr
                            .status
                            .as_ref()
                            .and_then(|s| s.port)
                            .unwrap_or(VR_STREAM_PORT);
                        self.vr.usb.clear();
                        self.vr.was_held = false;
                        if self.over_lab() {
                            self.vr.usb = lab_usb.as_ref().and_then(Value::as_str).unwrap_or_default().into();
                        } else {
                            std::thread::spawn(move || _ = adb_reverse(port, true));
                        }
                    }
                    _ => {}
                }
                if what == "poll" {
                    self.vr.perf.push(Instant::now(), &status);
                }
                self.vr.status = Some(status);
            }
            "pose" => {
                if reply["took"] == false {
                    self.vr.say("The game dropped the sample as stale", true);
                } else {
                    self.vr
                        .say(format!("Pose sent (id {})", reply["id"]), false);
                }
            }
            "recordings" => match serde_json::from_value::<VrRecordingsReply>(reply) {
                Ok(r) => {
                    self.vr.say(
                        format!("{} recordings in {}", r.files.len(), r.dir),
                        false,
                    );
                    if self
                        .vr
                        .picked
                        .as_ref()
                        .is_none_or(|p| !r.files.iter().any(|f| &f.name == p))
                    {
                        self.vr.picked = r.files.first().map(|f| f.name.clone());
                    }
                    self.vr.recordings = r.files;
                }
                Err(e) => self
                    .vr
                    .say(format!("The recordings answer does not read: {e}"), true),
            },
            "replay" => match serde_json::from_value::<VrReplayReply>(reply) {
                Ok(r) => {
                    self.vr.replay = None;
                    self.vr.say(
                        format!(
                            "Replaying {}: {} samples, {:.1} s at x{}",
                            r.file, r.samples, r.span_s, r.speed
                        ),
                        false,
                    );
                }
                Err(e) => self
                    .vr
                    .say(format!("The replay answer does not read: {e}"), true),
            },
            "replay-stop" => match serde_json::from_value::<VrReplayStatus>(reply) {
                Ok(r) => {
                    self.vr.say(
                        format!(
                            "Replay stopped after {} of {} samples; aim error mean {:.2} deg, max {:.2} deg over {} ticks",
                            r.posted, r.total, r.aim.mean_deg, r.aim.max_deg, r.aim.n
                        ),
                        false,
                    );
                    self.vr.replay = Some(r);
                }
                Err(e) => self
                    .vr
                    .say(format!("The replay status does not read: {e}"), true),
            },
            "capture" | "frame" => match serde_json::from_value::<VrCaptureReply>(reply) {
                Ok(r) => match read_png(&r.path) {
                    Ok((size, rgba)) => {
                        self.vr.shot_rev += 1;
                        let rev = self.vr.shot_rev;
                        // A wide shot names its lens: `wide (fisheye 150 deg)`.
                        let view = match (r.projection, r.fov_deg) {
                            (Some(p), Some(fov)) => format!("{} ({} {:.0} deg)", r.view, p.name(), fov),
                            _ => r.view,
                        };
                        if what == "frame" {
                            self.editor.stream.frames += 1;
                            // A frame that comes answers the last one's failure.
                            if self.vr.error {
                                self.vr.say("", false);
                            }
                        } else {
                            self.vr.say(
                                format!(
                                    "Captured {} at {}x{}, pose {}",
                                    view, size[0], size[1], r.pose_id
                                ),
                                false,
                            );
                        }
                        self.vr.shot = Some(Shot {
                            path: r.path.into(),
                            size,
                            view,
                            rgba,
                            rev,
                        });
                    }
                    Err(why) => self
                        .vr
                        .say(format!("The capture does not read: {why}"), true),
                },
                Err(e) => self
                    .vr
                    .say(format!("The capture answer does not read: {e}"), true),
            },
            _ => {}
        }
    }
}

#[cfg(test)]
#[test]
fn switching_games_retires_the_preview_but_preserves_capture_ids_and_settings() {
    let mut vr = State {
        usb: "old route".into(),
        pending: Some("frame"),
        shots: 3,
        shot_rev: 22,
        wide: WideSettings { hud: true, ..Default::default() },
        wide_loaded: true,
        shot: Some(Shot {
            path: "old.png".into(),
            view: "eyes".into(),
            size: [2, 1],
            rgba: vec![0; 8],
            rev: 22,
        }),
        ..Default::default()
    };
    vr.new_session();
    assert!(vr.shot.is_none() && !vr.busy() && vr.usb.is_empty());
    assert_eq!((vr.shots, vr.shot_rev), (3, 22));
    assert!(vr.wide_loaded && vr.wide.hud);
}

/// An RGBA8 PNG: size and pixels.
pub fn read_png(path: &str) -> Result<([u32; 2], Vec<u8>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("the PNG is too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => return Err(format!("color type {other:?} is not RGB or RGBA")),
    };
    Ok(([info.width, info.height], rgba))
}
