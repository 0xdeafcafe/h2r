//! One eye wire connection (`GET /eyes/wire`, upgraded to
//! `h2-eye-wire/1`): the frames out, the headset's reports in, on one
//! socket (docs/extensions/game/vr-head-look.md, "The eye wire"; the
//! framing in [`crate::eye_wire`]).
//!
//! The serving thread writes; a reader thread parses the headset's
//! messages into [`Inbound`] and wakes it. Pacing and rate are
//! [`super::eye_feedback::Pacer`]'s.

use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use agent_proto_vr::{VrPerfWire, VrStageMs};

use super::eye_feedback::{Pacer, WINDOW};
use crate::eye_wire::{self, ClockSync, FromApp, Outcome};
use crate::render_record::Codec;

/// The Mac's wire clock: ns since the first call.
pub fn wire_now_ns() -> u64 {
    static T0: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    T0.elapsed().as_nanos() as u64
}

fn ns_of(at: Instant) -> u64 {
    let now = Instant::now();
    wire_now_ns().saturating_sub(now.saturating_duration_since(at).as_nanos() as u64)
}

/// A send queue this long is stale: drop it all and recover (ALVR's
/// `max_queued_server_video_frames`).
const STALE_QUEUE: usize = 3;
const PING_EVERY: Duration = Duration::from_millis(250);
/// The least time between two key requests (ALVR's `minimum_idr_interval_ms`).
const KEY_GAP: Duration = Duration::from_millis(100);
/// How long the writer waits for a report or a unit before it looks again.
const WAKE: Duration = Duration::from_millis(5);
/// Frames remembered for their `DONE`.
const SENT_KEPT: usize = 64;

/// The headset's messages, as the reader thread parsed them, with when
/// each arrived.
#[derive(Default)]
struct Inbound {
    queue: VecDeque<(FromApp, Instant)>,
    closed: Option<&'static str>,
}

struct Shared {
    inbound: Mutex<Inbound>,
    woke: Condvar,
}

/// What the writer remembers of a frame it sent, for its reports.
struct SentFrame {
    seq: u64,
    ltr_token: u64,
    /// The pose's `XrTime` (the headset's clock), 0 for none.
    pose_time_ns: i64,
    /// The headset's clock when the frame was off its socket.
    received_ns: Option<u64>,
}

/// The second's samples for the status block.
#[derive(Default)]
struct Samples {
    one_way: Vec<f32>,
    app_queue: Vec<f32>,
    decode: Vec<f32>,
    display: Vec<f32>,
    pose_to_photon: Vec<f32>,
}

fn stage(v: &mut [f32]) -> VrStageMs {
    v.sort_by(f32::total_cmp);
    VrStageMs { p50: agent_proto_vr::quantile(v, 0.5), p95: agent_proto_vr::quantile(v, 0.95) }
}

fn ms(ns: u64) -> f32 {
    ns as f32 / 1e6
}

/// Reads the headset's messages until the socket ends.
fn read_loop(mut reader: BufReader<TcpStream>, shared: Arc<Shared>) {
    let why = loop {
        let mut head = [0u8; eye_wire::HEADER_LEN];
        if let Err(e) = reader.read_exact(&mut head) {
            if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) {
                if shared.inbound.lock().unwrap_or_else(|e| e.into_inner()).closed.is_some() {
                    break "the writer ended";
                }
                continue;
            }
            break "the headset closed the socket";
        }
        let header = eye_wire::Header::parse(&head);
        if header.len > eye_wire::MAX_PAYLOAD {
            break "a message over the limit";
        }
        let mut payload = vec![0; header.len as usize];
        if reader.read_exact(&mut payload).is_err() {
            break "the headset closed the socket mid-message";
        }
        let arrived = Instant::now();
        let Some(message) = eye_wire::parse_from_app(header.kind, &payload) else {
            // An unknown kind from a newer app: skipped, as the framing allows.
            continue;
        };
        let mut inbound = shared.inbound.lock().unwrap_or_else(|e| e.into_inner());
        if inbound.queue.len() < 1024 {
            inbound.queue.push_back((message, arrived));
        }
        drop(inbound);
        shared.woke.notify_one();
    };
    let mut inbound = shared.inbound.lock().unwrap_or_else(|e| e.into_inner());
    inbound.closed.get_or_insert(why);
    drop(inbound);
    shared.woke.notify_one();
}

/// Serves one upgraded connection until the headset goes, a newer client
/// takes the stream, or the encoder gives up. `reader` is the request's
/// own reader: bytes the headset sent behind the upgrade are in it.
pub(super) fn serve(stream: &mut TcpStream, reader: BufReader<TcpStream>) {
    use crate::head_eyes;
    if !head_eyes::available() {
        let body = b"this build has no eye encoder; the stream is macOS VideoToolbox only";
        let head = format!(
            "HTTP/1.1 501 Not Implemented\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        _ = stream.write_all(head.as_bytes());
        _ = stream.write_all(body);
        return;
    }
    // One viewer, the newest: as `/eyes` (`super::serve_eyes`).
    let ticket = super::EYES_TICKET.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let opened_in = super::generation();
    let _open = crate::head_pose_adb::EyesGuard::new();
    let _reader_lock = super::EYES_READER.lock().unwrap_or_else(|e| e.into_inner());
    if super::eyes_end(ticket, opened_in).is_some() {
        return;
    }
    let _ = stream.set_write_timeout(Some(super::EYES_WRITE_TIMEOUT));
    let upgrade = format!(
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: {}\r\nconnection: upgrade\r\n\r\n",
        eye_wire::UPGRADE
    );
    if stream.write_all(upgrade.as_bytes()).is_err() {
        return;
    }
    let shared = Arc::new(Shared { inbound: Mutex::new(Inbound::default()), woke: Condvar::new() });
    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_millis(500)));
    let reading = {
        let shared = shared.clone();
        std::thread::Builder::new().name("head-eyes-wire-read".to_owned()).spawn(move || read_loop(reader, shared))
    };
    if reading.is_err() {
        return;
    }
    head_eyes::set_profile(head_eyes::Profile::Immersive);
    head_eyes::attach();
    crate::stream_perf::route(stream.peer_addr().ok().map(|a| a.ip()));
    let ended = run(stream, &shared, ticket, opened_in);
    crate::stream_perf::route(None);
    crate::stream_perf::wire(None);
    shared.inbound.lock().unwrap_or_else(|e| e.into_inner()).closed.get_or_insert("the writer ended");
    eprintln!("head pose: eye wire ended: {ended}");
    let _ = stream.shutdown(std::net::Shutdown::Both);
    if let Ok(reading) = reading {
        let _ = reading.join();
    }
    head_eyes::detach();
}

/// Asks the encoder to recover a lost frame: a refresh where the session
/// keeps long-term references, else (or when `key`) a key picture, at most
/// one key per [`KEY_GAP`].
fn recover(key: bool, totals: &mut VrPerfWire, last_key_ask: &mut Option<Instant>) {
    let now = Instant::now();
    let key = key || !crate::head_eyes::ltr_on();
    if key {
        if last_key_ask.is_some_and(|at| now.duration_since(at) < KEY_GAP) {
            return;
        }
        *last_key_ask = Some(now);
        totals.keys_asked += 1;
    }
    totals.recoveries += 1;
    crate::head_eyes::request_recovery(key);
}

/// How long a new connection waits for the app's HELLO before streaming.
const APP_HELLO_WAIT: Duration = Duration::from_millis(500);

fn run(stream: &mut TcpStream, shared: &Shared, ticket: u64, opened_in: u64) -> &'static str {
    use crate::head_eyes;
    // The app's HELLO says whether it decodes Main10; it comes at once
    // after the upgrade, so the first session is made at the right depth.
    let asked = Instant::now();
    while asked.elapsed() < APP_HELLO_WAIT {
        let hello = {
            let inbound = shared.inbound.lock().unwrap_or_else(|e| e.into_inner());
            inbound.queue.iter().find_map(|(m, _)| match m {
                FromApp::Hello { caps, .. } => Some(*caps),
                _ => None,
            })
        };
        if let Some(caps) = hello {
            head_eyes::set_client_eight_bit(caps & eye_wire::APP_CAP_MAIN10 == 0);
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let now = Instant::now();
    let mut pacer = Pacer::new(now);
    let mut encoder_epoch = head_eyes::restart_immersive(pacer.mbps);
    let hello = eye_wire::hello(&eye_wire::Hello {
        codec: eye_wire::CODEC_HEVC,
        bit_depth: if head_eyes::wants_ten_bit() { 10 } else { 8 },
        caps: if head_eyes::ltr_on() { eye_wire::CAP_LTR } else { 0 },
        session: ticket,
        server_ns: wire_now_ns(),
        frame_rate: 72,
    });
    if stream.write_all(&hello).is_err() {
        return "the headset's socket failed";
    }
    let mut clock = ClockSync::default();
    let mut pings: VecDeque<(u32, u64)> = VecDeque::new();
    let mut ping_id = 0u32;
    let mut next_ping = now;
    let mut seq = 0u64;
    let mut last_entry: Option<u64> = None;
    // The decoder starts at a key: nothing before one is sent.
    let mut await_decodable = true;
    let mut sent: VecDeque<SentFrame> = VecDeque::new();
    let mut samples = Samples::default();
    let mut totals = VrPerfWire { protocol: Some(eye_wire::UPGRADE.to_owned()), window: WINDOW, ..Default::default() };
    let mut last_key_ask: Option<Instant> = None;
    let mut next_report = now + Duration::from_secs(1);
    let mut key_deadline = now + super::EYES_KEY_TIMEOUT;
    let mut last_unit = now;
    loop {
        if let Some(reason) = super::eyes_end(ticket, opened_in) {
            return reason;
        }
        let now = Instant::now();
        // The headset's reports.
        let (messages, closed) = {
            let mut inbound = shared.inbound.lock().unwrap_or_else(|e| e.into_inner());
            (std::mem::take(&mut inbound.queue), inbound.closed)
        };
        if let Some(why) = closed {
            return why;
        }
        for (message, arrived) in messages {
            match message {
                FromApp::Hello { version, caps, display_hz, .. } => {
                    eprintln!("head pose: eye wire app v{version}, caps {caps:#x}, display {display_hz} Hz");
                    // No Main10 bit: the headset cannot decode it, so the
                    // stream is 8-bit Main (`head_eyes::wants_ten_bit`).
                    head_eyes::set_client_eight_bit(caps & eye_wire::APP_CAP_MAIN10 == 0);
                }
                FromApp::Received { seq: got, t_done_ns, .. } => {
                    let Some((at, key)) = pacer.received(got) else { continue };
                    crate::stream_perf::acked(Some(arrived.saturating_duration_since(at)));
                    if let Some(frame) = sent.iter_mut().find(|f| f.seq == got) {
                        frame.received_ns = Some(t_done_ns);
                    }
                    // One way on the shared clock; until the first pong,
                    // the receipt's own arrival (an upper bound).
                    let one_way = match clock.to_server(t_done_ns) {
                        Some(done) => Duration::from_nanos(done.saturating_sub(ns_of(at))),
                        None => arrived.saturating_duration_since(at),
                    };
                    samples.one_way.push(one_way.as_secs_f32() * 1e3);
                    if let Some(mbps) = pacer.observe((!key).then_some(one_way), None, now) {
                        eprintln!("head pose: eye wire rate down to {mbps} Mbit/s (one way {:.1} ms)", one_way.as_secs_f32() * 1e3);
                        head_eyes::set_immersive_rate(mbps);
                    }
                }
                FromApp::Done { seq: got, outcome, t_queued_ns, t_decoded_ns, t_display_ns, .. } => {
                    let frame = sent.iter().find(|f| f.seq == got);
                    match outcome {
                        Outcome::Shown | Outcome::Stale => {
                            if let Some(frame) = frame {
                                head_eyes::ltr_decoded(frame.ltr_token);
                            }
                        }
                        _ => totals.dropped_headset += 1,
                    }
                    if outcome == Outcome::Stale {
                        totals.superseded += 1;
                    }
                    let mut decode = None;
                    if outcome.decoded() && t_decoded_ns > t_queued_ns && t_queued_ns > 0 {
                        let d = t_decoded_ns - t_queued_ns;
                        decode = Some(Duration::from_nanos(d));
                        samples.decode.push(ms(d));
                    }
                    if let Some(received) = frame.and_then(|f| f.received_ns)
                        && t_queued_ns >= received
                    {
                        samples.app_queue.push(ms(t_queued_ns - received));
                    }
                    let mut display = None;
                    if outcome == Outcome::Shown && t_display_ns > t_decoded_ns && t_decoded_ns > 0 {
                        display = Some(ms(t_display_ns - t_decoded_ns));
                        samples.display.push(ms(t_display_ns - t_decoded_ns));
                        if let Some(frame) = frame
                            && frame.pose_time_ns > 0
                            && t_display_ns as i64 > frame.pose_time_ns
                        {
                            samples.pose_to_photon.push(ms(t_display_ns - frame.pose_time_ns as u64));
                        }
                    }
                    if decode.is_some() || display.is_some() {
                        head_eyes::note_client(decode.map(|d| d.as_secs_f32() * 1e3), display);
                    }
                    if let Some(mbps) = pacer.observe(None, decode, now) {
                        eprintln!("head pose: eye wire rate down to {mbps} Mbit/s (decode)");
                        head_eyes::set_immersive_rate(mbps);
                    }
                }
                FromApp::Recover { key, .. } => recover(key, &mut totals, &mut last_key_ask),
                FromApp::Pong { id, server_ns, client_recv_ns, client_send_ns } => {
                    if let Some(at) = pings.iter().position(|&(p, _)| p == id) {
                        let (_, t1) = pings[at];
                        pings.drain(..=at);
                        if t1 == server_ns {
                            clock.add(t1, client_recv_ns, client_send_ns, ns_of(arrived));
                        }
                    }
                }
                FromApp::Stats { fps, display_hz, displayed, dropped } => {
                    crate::stream_perf::client(crate::stream_perf::Client {
                        fps: Some(fps),
                        display_hz: (display_hz > 0.0).then_some(display_hz),
                        displayed: Some(displayed),
                        dropped: Some(dropped),
                    });
                }
            }
        }
        if pacer.stalled(now) {
            return "the headset stopped receiving eye frames";
        }
        if let Some(mbps) = pacer.tick(now) {
            head_eyes::set_immersive_rate(mbps);
        }
        if now >= next_ping {
            next_ping = now + PING_EVERY;
            ping_id = ping_id.wrapping_add(1);
            let t1 = wire_now_ns();
            if pings.len() >= 8 {
                pings.pop_front();
            }
            pings.push_back((ping_id, t1));
            if stream.write_all(&eye_wire::ping(ping_id, t1)).is_err() {
                return "the headset's socket failed";
            }
        }
        if now >= next_report {
            next_report = now + Duration::from_secs(1);
            let best = clock.best();
            let block = VrPerfWire {
                clock_offset_ms: best.map(|(o, _)| o as f64 / 1e6),
                clock_rtt_ms: best.map(|(_, r)| ms(r)),
                one_way_ms: stage(&mut samples.one_way),
                app_queue_ms: stage(&mut samples.app_queue),
                decode_ms: stage(&mut samples.decode),
                display_ms: stage(&mut samples.display),
                pose_to_photon_ms: stage(&mut samples.pose_to_photon),
                in_flight: pacer.in_flight(),
                rate_mbps: Some(pacer.mbps as f32),
                ltr: head_eyes::ltr_on(),
                ..totals.clone()
            };
            samples = Samples::default();
            crate::stream_perf::wire(Some(block));
        }
        if now.duration_since(last_unit) >= super::EYES_SILENT {
            eprintln!("head pose: eye wire had no unit from the encoder for {} s; restarting its session", super::EYES_SILENT.as_secs());
            encoder_epoch = head_eyes::restart_immersive(pacer.mbps);
            await_decodable = true;
            last_unit = now;
        }
        if super::key_wait_over(seq == 0, now, key_deadline, head_eyes::key_pending()) {
            return "the encoder did not produce a fresh key picture";
        }
        if seq == 0 && now >= key_deadline {
            key_deadline = now + super::EYES_KEY_TIMEOUT;
        }
        if !pacer.room() {
            let guard = shared.inbound.lock().unwrap_or_else(|e| e.into_inner());
            let _ = shared.woke.wait_timeout_while(guard, WAKE, |i| i.queue.is_empty() && i.closed.is_none());
            continue;
        }
        // Stale: a queue this deep shows a picture this many frames old.
        // All of it goes, and the encoder recovers with its next frame.
        if head_eyes::ring_len() >= STALE_QUEUE {
            let dropped = head_eyes::drain(Duration::ZERO);
            totals.dropped_mac += dropped.len() as u64;
            if let Some(newest) = dropped.last() {
                last_entry = Some(newest.seq);
            }
            await_decodable = true;
            recover(false, &mut totals, &mut last_key_ask);
            continue;
        }
        let Some(entry) = head_eyes::take_next(WAKE) else { continue };
        if entry.encoder_epoch < encoder_epoch {
            continue;
        }
        last_unit = Instant::now();
        let gap = last_entry.is_some_and(|last| entry.seq != last + 1);
        last_entry = Some(entry.seq);
        let decodable = entry.key_picture || entry.refresh;
        if gap && !decodable && !await_decodable {
            // The ring dropped a unit this one may refer to.
            await_decodable = true;
            recover(false, &mut totals, &mut last_key_ask);
        }
        if await_decodable {
            if !decodable {
                totals.dropped_mac += 1;
                continue;
            }
            await_decodable = false;
        }
        let (au, record, hud) = eye_wire::take_apart(&entry.bytes, Codec::Hevc);
        let ranges = eye_wire::slice_ranges(&au);
        seq += 1;
        let t_sent = wire_now_ns();
        let pose_at = head_eyes::pose_received(&entry);
        let mut flags = 0;
        if entry.key_picture {
            flags |= eye_wire::FRAME_KEY;
        }
        if entry.refresh {
            flags |= eye_wire::FRAME_REFRESH;
        }
        if entry.ltr_token != 0 {
            flags |= eye_wire::FRAME_LTR;
        }
        if hud.is_some() {
            flags |= eye_wire::FRAME_HUD;
        }
        let header = eye_wire::Frame {
            seq,
            frame_id: entry.frame_id,
            pose_id: record.map_or(0, |r| r.pose.pose_id),
            epoch: entry.encoder_epoch as u32,
            flags,
            slices: ranges.len() as u16,
            bytes: au.len() as u32,
            t_pose_ns: pose_at.map_or(0, ns_of),
            t_encoded_ns: ns_of(entry.encoded_at),
            t_sent_ns: t_sent,
            ltr_token: entry.ltr_token,
            record: record.as_ref().map_or_else(Vec::new, crate::render_record::encode_body),
        };
        let mut out = eye_wire::frame(&header);
        if let Some(hud) = &hud {
            out.extend_from_slice(&eye_wire::hud(seq, hud));
        }
        for (index, range) in ranges.iter().enumerate() {
            out.extend_from_slice(&eye_wire::slice(seq, index as u16, range.start as u32, &au[range.clone()]));
        }
        let began = Instant::now();
        if stream.write_all(&out).is_err() {
            return "the headset's socket failed";
        }
        crate::stream_perf::write_took(began.elapsed());
        pacer.sent(seq, began, entry.key_picture);
        if sent.len() >= SENT_KEPT {
            sent.pop_front();
        }
        sent.push_back(SentFrame {
            seq,
            ltr_token: entry.ltr_token,
            pose_time_ns: record.map_or(0, |r| r.pose.time_ns),
            received_ns: None,
        });
        head_eyes::sent(&entry);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_wire_clock_runs_forward_and_maps_instants_before_now() {
        let a = super::wire_now_ns();
        let earlier = std::time::Instant::now() - std::time::Duration::from_millis(1);
        let b = super::wire_now_ns();
        assert!(b >= a);
        assert!(super::ns_of(earlier) <= b);
    }
}
