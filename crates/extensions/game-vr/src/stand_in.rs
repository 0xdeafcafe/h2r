//! `vr.stream.measure`: a stand-in for a headset, in this process
//! (`agent_proto_vr::measure`; docs/extensions/game/vr-head-look.md,
//! "Measuring without a headset").
//!
//! It takes the stream as the Quest app does, over the loopback and in the
//! app's own words (`eye_wire`), and sends a slowly turning head, unless
//! something else moves it (`still`: `vr.replay` plays a motion). The game
//! draws, reads back, encodes and paces as it does for a headset, so
//! `vr.stream.frames` holds real times up to the socket. What comes after is
//! [`Pretend`]: a link, a decoder and a panel of the lengths the caller gave.
//! It refuses while anything else takes the stream.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use agent_proto_vr::{VR_STREAM_PORT, VrStreamMeasureParams, VrStreamMeasureReply, VrStreamStartParams};
use timeline::host_clock::Instant;

use crate::eye_wire::{self, FromApp, Kind, Outcome};
use crate::head_pose_server::{self as server, BenchSample, XrPose, wire_now_ns};

/// Where a standing head is, metres above the floor.
const HEAD_M: f32 = 1.6;
/// The head goes to each side and back in this long, seconds.
const TURN_S: f32 = 4.0;
/// How long the connection's threads wait before they look round again.
const LOOK: Duration = Duration::from_millis(50);

/// The one that runs, or ran last.
struct Run {
    of: VrStreamMeasureParams,
    from: u64,
    /// `true` once it is over; whoever ends it says so.
    over: Arc<Over>,
}

#[derive(Default)]
struct Over {
    over: Mutex<bool>,
    said: Condvar,
}

impl Over {
    fn is(&self) -> bool {
        *self.over.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self) {
        *self.over.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.said.notify_all();
    }

    /// Waits until it is over or `time` has gone by; whether it is over.
    fn within(&self, time: Duration) -> bool {
        let over = self.over.lock().unwrap_or_else(|e| e.into_inner());
        *self.said.wait_timeout_while(over, time, |over| !*over).unwrap_or_else(|e| e.into_inner()).0
    }
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn running() -> bool {
    held().as_ref().is_some_and(|r| !r.over.is())
}

fn reply(run: Option<&Run>) -> VrStreamMeasureReply {
    run.map_or_else(VrStreamMeasureReply::default, |r| VrStreamMeasureReply { running: !r.over.is(), of: Some(r.of), from: r.from })
}

/// `vr.stream.measure`: starts one, ends one (`stop`).
pub fn measure(p: VrStreamMeasureParams) -> Result<VrStreamMeasureReply, String> {
    p.check()?;
    let mut run = held();
    let runs = run.as_ref().is_some_and(|r| !r.over.is());
    if p.stop {
        if let Some(r) = run.as_ref() {
            r.over.end();
        }
        return Ok(reply(run.as_ref()));
    }
    if runs {
        return Err("a stand-in runs already: `stop` ends it".into());
    }
    if crate::head_eyes::wants() {
        return Err("something takes the stream already: a stand-in would turn it off".into());
    }
    if !crate::head_eyes::available() {
        return Err("this build has no eye encoder".into());
    }
    let opened = server::service().is_none();
    let status = crate::head_look_glue::vr_stream_open(VrStreamStartParams::default(), "vr.stream.measure")
        .or_else(|why| server::service().is_some().then(crate::head_look_glue::vr_stream_status).ok_or(why))?;
    let port = status.port.unwrap_or(VR_STREAM_PORT);
    let over = Arc::new(Over::default());
    let from = crate::stream_frames::last() + 1;
    let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
        std::thread::Builder::new().name(name.to_owned()).spawn(f).map(drop).map_err(|e| format!("no thread for the stand-in: {e}"))
    };
    let started = {
        let (heads, wire, clock) = (over.clone(), over.clone(), over.clone());
        let head = if p.still { Ok(()) } else { spawn("vr-stand-in-head", Box::new(move || turn_head(p, &heads))) };
        head.and_then(|()| {
            spawn("vr-stand-in-wire", Box::new(move || {
                if let Err(why) = take_stream(p, port, &wire) {
                    eprintln!("vr stand-in: {why}");
                }
                wire.end();
            }))
        })
        .and_then(|()| {
            spawn("vr-stand-in-clock", Box::new(move || {
                clock.within(Duration::from_secs_f32(p.seconds));
                clock.end();
                if opened {
                    crate::head_look_glue::vr_stream_stop();
                } else {
                    server::clear_immersive();
                }
            }))
        })
    };
    if let Err(why) = started {
        over.end();
        return Err(why);
    }
    *run = Some(Run { of: p, from, over });
    Ok(reply(run.as_ref()))
}

/// The yaw at `t` seconds, radians.
fn yaw(turn_deg: f32, t: f32) -> f32 {
    turn_deg.to_radians() * (t * std::f32::consts::TAU / TURN_S).sin()
}

/// Sends a head position a refresh, all of one epoch: a new one would be a
/// recentre.
fn turn_head(p: VrStreamMeasureParams, over: &Over) {
    let epoch = server::immersive_pose().map_or(1, |pose| pose.epoch.saturating_add(1));
    let (began, step) = (Instant::now(), Duration::from_secs_f32(1.0 / p.refresh_hz));
    for id in 1_u32.. {
        let half = yaw(p.turn_deg, began.elapsed().as_secs_f32()) * 0.5;
        let head = XrPose { q: [0.0, half.sin(), 0.0, half.cos()], p: [0.0, HEAD_M, 0.0] };
        let mut pose = server::bench_sample(BenchSample { head, extent: Some(p.eye), ..BenchSample::default() }, epoch, u64::from(id));
        pose.time = wire_now_ns() as i64;
        server::apply_immersive(pose);
        if over.within((began + step * id).saturating_duration_since(Instant::now())) {
            return;
        }
    }
}

/// The parts of the way the Mac does not have, in nanoseconds of the wire's
/// clock: when the link, the decoder and the panel are done with each frame,
/// and what the headset would say of it then.
struct Pretend {
    p: VrStreamMeasureParams,
    /// When the link and the decoder are next free.
    link: u64,
    decoder: u64,
    /// What is still to be said, the soonest first.
    says: VecDeque<(u64, FromApp)>,
}

impl Pretend {
    fn new(p: VrStreamMeasureParams) -> Self {
        Self { p, link: 0, decoder: 0, says: VecDeque::new() }
    }

    fn say(&mut self, at: u64, message: FromApp) {
        let place = self.says.partition_point(|(t, _)| *t <= at);
        self.says.insert(place, (at, message));
    }

    /// Frame `seq` of `bytes`, whose first byte came at `first` and last at
    /// `last`.
    fn frame(&mut self, seq: u64, bytes: u64, first: u64, last: u64) {
        let ns = |ms: f32| (f64::from(ms) * 1e6) as u64;
        let held = ns(self.p.link_ms);
        let carried = ns(self.p.on_the_way_ms(bytes)) - held;
        // The link carries one frame after another; the way there is as long
        // for each.
        self.link = last.max(self.link) + carried;
        let received = self.link + held;
        let queued = received.max(self.decoder);
        self.decoder = queued + ns(self.p.decode_ms).max(1);
        let refresh = (1e9 / f64::from(self.p.refresh_hz)) as u64;
        let shown = self.decoder.div_ceil(refresh) * refresh;
        // Two pictures ready for one refresh: the newer is the one shown.
        for (_, said) in &mut self.says {
            if let FromApp::Done { outcome, t_latched_ns, t_display_ns, .. } = said
                && *t_display_ns == shown
            {
                (*outcome, *t_latched_ns, *t_display_ns) = (Outcome::Stale, 0, 0);
            }
        }
        self.say(received, FromApp::Received { seq, t_first_ns: first, t_done_ns: received });
        let done = FromApp::Done {
            seq,
            outcome: Outcome::Shown,
            t_queued_ns: queued,
            t_decoded_ns: self.decoder,
            t_latched_ns: shown,
            t_display_ns: shown,
        };
        self.say(shown, done);
    }

    /// What is to be said by `now`.
    fn due(&mut self, now: u64) -> Option<FromApp> {
        self.says.front().filter(|(at, _)| *at <= now)?;
        self.says.pop_front().map(|(_, m)| m)
    }

    fn next(&self) -> Option<u64> {
        self.says.front().map(|(at, _)| *at)
    }
}

/// Takes the stream until it ends or `over` does.
fn take_stream(p: VrStreamMeasureParams, port: u16, over: &Over) -> Result<(), String> {
    let said = |what: &'static str| move |e: std::io::Error| format!("{what}: {e}");
    let mut socket = TcpStream::connect(("127.0.0.1", port)).map_err(said("no way to the stream"))?;
    let _ = socket.set_nodelay(true);
    let ask = format!("GET {} HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: upgrade\r\nupgrade: {}\r\n\r\n", eye_wire::PATH, eye_wire::UPGRADE);
    socket.write_all(ask.as_bytes()).map_err(said("the stream was not asked for"))?;
    let mut reader = BufReader::new(socket.try_clone().map_err(said("no second end"))?);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(said("no answer"))?;
    if !line.contains(" 101 ") {
        return Err(format!("the stream is refused: {}", line.trim()));
    }
    while line.trim_end() != "" {
        line.clear();
        if reader.read_line(&mut line).map_err(said("half an answer"))? == 0 {
            return Err("half an answer".into());
        }
    }
    let hello = FromApp::Hello { version: eye_wire::VERSION, caps: eye_wire::APP_CAP_MAIN10, display_hz: p.refresh_hz, client_ns: wire_now_ns() };
    socket.write_all(&eye_wire::encode_from_app(&hello)).map_err(said("no greeting"))?;
    let shared = (Mutex::new(Pretend::new(p)), Condvar::new());
    std::thread::scope(|threads| {
        let mut out = socket.try_clone().map_err(said("no second end"))?;
        let shared = &shared;
        threads.spawn(move || {
            answer(&mut out, shared, over);
            // Wakes the reader below out of its read.
            let _ = out.shutdown(Shutdown::Both);
        });
        let read = read_frames(&mut reader, &mut socket, shared);
        over.end();
        read
    })
}

/// Says each thing when it is time to.
fn answer(out: &mut TcpStream, (pretend, came): &(Mutex<Pretend>, Condvar), over: &Over) {
    while !over.is() {
        let mut guard = pretend.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(message) = guard.due(wire_now_ns()) {
            drop(guard);
            if out.write_all(&eye_wire::encode_from_app(&message)).is_err() {
                return;
            }
            guard = pretend.lock().unwrap_or_else(|e| e.into_inner());
        }
        let wait = guard.next().map_or(LOOK, |at| Duration::from_nanos(at.saturating_sub(wire_now_ns())).min(LOOK));
        drop(came.wait_timeout(guard, wait).unwrap_or_else(|e| e.into_inner()));
    }
}

/// Reads frames until the socket ends. A ping is answered at once.
fn read_frames(reader: &mut impl Read, back: &mut TcpStream, (pretend, came): &(Mutex<Pretend>, Condvar)) -> Result<(), String> {
    /// The frame being read: its number, its bytes and those still to come,
    /// and when its first came.
    struct Coming {
        seq: u64,
        bytes: u64,
        left: u64,
        first: u64,
    }
    let mut coming: Option<Coming> = None;
    let mut payload = Vec::new();
    loop {
        let mut head = [0; eye_wire::HEADER_LEN];
        if reader.read_exact(&mut head).is_err() {
            return Ok(());
        }
        let first = wire_now_ns();
        let header = eye_wire::Header::parse(&head);
        if header.len > eye_wire::MAX_PAYLOAD {
            return Err("a message over the limit".into());
        }
        payload.resize(header.len as usize, 0);
        if reader.read_exact(&mut payload).is_err() {
            return Ok(());
        }
        match Kind::from_u8(header.kind) {
            Some(Kind::Frame) => {
                let f = eye_wire::parse_frame(&payload).ok_or("a frame this build cannot read")?;
                coming = Some(Coming { seq: f.seq, bytes: u64::from(f.bytes), left: u64::from(f.bytes), first });
            }
            Some(Kind::Slice) => {
                let Some(c) = coming.as_mut() else { continue };
                c.left = c.left.saturating_sub(payload.len().saturating_sub(eye_wire::SLICE_FIXED) as u64);
                if c.left == 0 {
                    let last = wire_now_ns();
                    pretend.lock().unwrap_or_else(|e| e.into_inner()).frame(c.seq, c.bytes, c.first, last);
                    came.notify_one();
                    coming = None;
                }
            }
            Some(Kind::Ping) => {
                let (id, server_ns) = eye_wire::parse_ping(&payload).ok_or("a ping this build cannot read")?;
                let pong = FromApp::Pong { id, server_ns, client_recv_ns: first, client_send_ns: wire_now_ns() };
                if back.write_all(&eye_wire::encode_from_app(&pong)).is_err() {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn pretend(link_ms: f32, link_mbps: f32, decode_ms: f32) -> Pretend {
        Pretend::new(VrStreamMeasureParams { refresh_hz: 100.0, link_ms, link_mbps, decode_ms, ..Default::default() })
    }

    fn all(p: &mut Pretend) -> Vec<FromApp> {
        std::iter::from_fn(|| p.due(u64::MAX)).collect()
    }

    #[test]
    fn a_frame_is_received_decoded_and_shown_at_a_refresh() {
        // A megabit at 100 a second is 10 ms, and 3 for the way.
        let mut p = pretend(3.0, 100.0, 5.0);
        p.frame(1, 125_000, 100 * MS, 101 * MS);
        assert_eq!(p.next(), Some(114 * MS));
        assert!(p.due(113 * MS).is_none(), "not before it is there");
        let said = all(&mut p);
        assert!(matches!(said[0], FromApp::Received { seq: 1, t_done_ns, .. } if t_done_ns == 114 * MS));
        let FromApp::Done { outcome, t_queued_ns, t_decoded_ns, t_display_ns, .. } = said[1] else { panic!("{said:?}") };
        assert_eq!((outcome, t_queued_ns, t_decoded_ns, t_display_ns), (Outcome::Shown, 114 * MS, 119 * MS, 120 * MS));
    }

    #[test]
    fn frames_wait_for_the_link_and_the_decoder_and_one_is_shown_a_refresh() {
        let mut p = pretend(0.0, 100.0, 0.0);
        p.frame(1, 125_000, 0, 0);
        p.frame(2, 125_000, MS, MS);
        assert_eq!(p.link, 20 * MS, "one after the other");
        let mut p = pretend(0.0, 0.0, 12.0);
        p.frame(1, 9, 0, 0);
        p.frame(2, 9, MS, MS);
        assert_eq!(p.decoder, 24 * MS);
        let mut p = pretend(0.0, 0.0, 1.0);
        p.frame(1, 9, 51 * MS, 51 * MS);
        p.frame(2, 9, 54 * MS, 54 * MS);
        let ends: Vec<Outcome> = all(&mut p).into_iter().filter_map(|m| match m { FromApp::Done { outcome, .. } => Some(outcome), _ => None }).collect();
        assert_eq!(ends, [Outcome::Stale, Outcome::Shown]);
    }

    #[test]
    fn the_head_goes_to_each_side_and_back() {
        assert_eq!(yaw(20.0, 0.0), 0.0);
        assert!((yaw(20.0, 1.0) - 20_f32.to_radians()).abs() < 1e-5);
        assert!((yaw(20.0, 3.0) + 20_f32.to_radians()).abs() < 1e-5);
        assert_eq!(yaw(0.0, 1.0), 0.0);
    }
}
