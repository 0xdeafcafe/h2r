//! `h2-eye-wire/1`: the eye stream's own protocol between the game and the
//! Quest app (docs/extensions/game/vr-head-look.md, "The eye wire"; the
//! reasoning in docs/extensions/game/notes/2026-12-07-eye-wire-protocol.md).
//!
//! The framing knows nothing of the transport. Over `adb reverse` the socket
//! opens as an HTTP upgrade ([`UPGRADE`]); any other byte stream starts at
//! the first message. Every message is an 8-byte [`Header`] (kind, flags,
//! reserved, payload length, little-endian) and its payload. The headset's
//! reader is `ship/platform/quest/app/src/main/cpp/eye_wire.c`, pinned to
//! the same bytes ([`tests::golden_bytes_match_the_apps_test`]).
//!
//! Pure: no sockets, no encoder. The connection is
//! `head_pose_server::eye_wire_serve`.

#[cfg(test)]
use crate::render_record::{Codec, RenderRecord};

/// The protocol's name and version, as the HTTP upgrade token.
pub const UPGRADE: &str = "h2-eye-wire/1";
pub const VERSION: u16 = 1;
/// The request path the upgrade is asked on.
pub const PATH: &str = "/eyes/wire";

pub const HEADER_LEN: usize = 8;
/// The largest payload either side accepts; a longer one is a broken stream.
pub const MAX_PAYLOAD: u32 = 16 << 20;
/// The most bytes of an access unit one [`Kind::Slice`] carries.
pub const SLICE_MAX: usize = 64 * 1024;

/// What a message is. `0x0_` go to the headset, `0x8_` come from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Hello = 0x01,
    Frame = 0x02,
    Slice = 0x03,
    Hud = 0x04,
    Ping = 0x05,
    AppHello = 0x81,
    Received = 0x82,
    Done = 0x83,
    Recover = 0x84,
    Pong = 0x85,
    Stats = 0x86,
}

impl Kind {
    pub fn from_u8(v: u8) -> Option<Kind> {
        Some(match v {
            0x01 => Kind::Hello,
            0x02 => Kind::Frame,
            0x03 => Kind::Slice,
            0x04 => Kind::Hud,
            0x05 => Kind::Ping,
            0x81 => Kind::AppHello,
            0x82 => Kind::Received,
            0x83 => Kind::Done,
            0x84 => Kind::Recover,
            0x85 => Kind::Pong,
            0x86 => Kind::Stats,
            _ => return None,
        })
    }
}

/// `HELLO` capability bit: the session keeps long-term references, so a
/// recovery is a refresh frame, not a key.
pub const CAP_LTR: u32 = 1;
/// The app's `HELLO` capability bits.
pub const APP_CAP_MAIN10: u16 = 1;
pub const APP_CAP_PARTIAL_FRAME: u16 = 2;

/// `FRAME` flags.
pub const FRAME_KEY: u16 = 1;
pub const FRAME_REFRESH: u16 = 2;
pub const FRAME_LTR: u16 = 4;
pub const FRAME_HUD: u16 = 8;

/// The fixed part of a `FRAME` payload; the record body follows.
pub const FRAME_FIXED: usize = 72;
pub const SLICE_FIXED: usize = 16;

/// What became of a frame on the headset (`DONE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Outcome {
    /// Decoded and latched for display.
    Shown = 0,
    /// Decoded, then superseded by a newer picture before display.
    Stale = 1,
    /// No decoder input buffer free: never decoded.
    Busy = 2,
    /// The decoder refused it.
    Error = 3,
    /// Dropped while waiting for a key or refresh after a loss.
    Skipped = 4,
}

impl Outcome {
    pub fn from_u8(v: u8) -> Option<Outcome> {
        Some(match v {
            0 => Outcome::Shown,
            1 => Outcome::Stale,
            2 => Outcome::Busy,
            3 => Outcome::Error,
            4 => Outcome::Skipped,
            _ => return None,
        })
    }
    /// The picture reached the decoder's output: it is a usable reference.
    pub fn decoded(self) -> bool {
        matches!(self, Outcome::Shown | Outcome::Stale)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub flags: u8,
    pub len: u32,
}

impl Header {
    pub fn parse(b: &[u8; HEADER_LEN]) -> Header {
        Header { kind: b[0], flags: b[1], len: u32::from_le_bytes([b[4], b[5], b[6], b[7]]) }
    }
}

fn message(kind: Kind, payload_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload_len);
    out.push(kind as u8);
    out.push(0);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(payload_len as u32).to_le_bytes());
    out
}

fn u16_at(p: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([p[at], p[at + 1]])
}
fn u32_at(p: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(p[at..at + 4].try_into().expect("4 bytes"))
}
fn u64_at(p: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(p[at..at + 8].try_into().expect("8 bytes"))
}
fn f32_at(p: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(p[at..at + 4].try_into().expect("4 bytes"))
}

/// The server's `HELLO`: who the stream is and what it can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    pub codec: u8,
    /// 8 today; the 10-bit lane sends 10.
    pub bit_depth: u8,
    pub caps: u32,
    pub session: u64,
    pub server_ns: u64,
    pub frame_rate: u32,
}

/// `HELLO` codec byte for HEVC.
pub const CODEC_HEVC: u8 = 1;

pub fn hello(h: &Hello) -> Vec<u8> {
    let mut out = message(Kind::Hello, 32);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.push(h.codec);
    out.push(h.bit_depth);
    out.extend_from_slice(&h.caps.to_le_bytes());
    out.extend_from_slice(&h.session.to_le_bytes());
    out.extend_from_slice(&h.server_ns.to_le_bytes());
    out.extend_from_slice(&h.frame_rate.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// One frame's header. Times are the Mac's clock (ns since the wire's
/// epoch, [`crate::head_pose_server`]'s `wire_now_ns`), 0 when unknown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub seq: u64,
    pub frame_id: u64,
    pub pose_id: u64,
    pub epoch: u32,
    pub flags: u16,
    pub slices: u16,
    pub bytes: u32,
    pub t_pose_ns: u64,
    pub t_encoded_ns: u64,
    pub t_sent_ns: u64,
    pub ltr_token: u64,
    /// The render record's body (`render_record::encode_body`), its own
    /// version in its first byte; empty for a frame with no record.
    pub record: Vec<u8>,
}

/// The `FRAME` payload layout:
///
/// | offset | field |
/// |---|---|
/// | 0 | seq u64 (per connection, +1 a frame sent) |
/// | 8 | frame id u64 (the render record's) |
/// | 16 | pose id u64 |
/// | 24 | encoder epoch u32 |
/// | 28 | flags u16 ([`FRAME_KEY`], [`FRAME_REFRESH`], [`FRAME_LTR`], [`FRAME_HUD`]) |
/// | 30 | slice count u16 |
/// | 32 | access unit bytes u32 |
/// | 36 | record length u16, reserved u16 |
/// | 40 | pose received, encoded, sent: 3 x u64 ns, the Mac's clock |
/// | 64 | LTR token u64 (0: none) |
/// | 72 | the record body |
pub fn frame(f: &Frame) -> Vec<u8> {
    let mut out = message(Kind::Frame, FRAME_FIXED + f.record.len());
    for v in [f.seq, f.frame_id, f.pose_id] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&f.epoch.to_le_bytes());
    out.extend_from_slice(&f.flags.to_le_bytes());
    out.extend_from_slice(&f.slices.to_le_bytes());
    out.extend_from_slice(&f.bytes.to_le_bytes());
    out.extend_from_slice(&(f.record.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    for v in [f.t_pose_ns, f.t_encoded_ns, f.t_sent_ns, f.ltr_token] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&f.record);
    out
}

pub fn parse_frame(p: &[u8]) -> Option<Frame> {
    if p.len() < FRAME_FIXED {
        return None;
    }
    let record_len = u16_at(p, 36) as usize;
    if p.len() != FRAME_FIXED + record_len {
        return None;
    }
    Some(Frame {
        seq: u64_at(p, 0),
        frame_id: u64_at(p, 8),
        pose_id: u64_at(p, 16),
        epoch: u32_at(p, 24),
        flags: u16_at(p, 28),
        slices: u16_at(p, 30),
        bytes: u32_at(p, 32),
        t_pose_ns: u64_at(p, 40),
        t_encoded_ns: u64_at(p, 48),
        t_sent_ns: u64_at(p, 56),
        ltr_token: u64_at(p, 64),
        record: p[FRAME_FIXED..].to_vec(),
    })
}

/// The byte ranges of `au` its slices carry: whole NAL units packed up to
/// [`SLICE_MAX`], a NAL longer than that cut at the limit. At least one
/// slice, so an empty unit still ends its frame.
pub fn slice_ranges(au: &[u8]) -> Vec<std::ops::Range<usize>> {
    if au.len() <= SLICE_MAX {
        return std::iter::once(0..au.len()).collect();
    }
    let mut out = Vec::new();
    let nal_starts: Vec<usize> = crate::render_record::nals(au).iter().map(|n| n.0).collect();
    let mut start = 0;
    let mut cuts = nal_starts.into_iter().filter(|&s| s > 0).chain(std::iter::once(au.len())).peekable();
    let mut end = 0;
    while let Some(&next) = cuts.peek() {
        if next - start <= SLICE_MAX {
            end = next;
            cuts.next();
            continue;
        }
        if end > start {
            out.push(start..end);
            start = end;
        } else {
            out.push(start..start + SLICE_MAX);
            start += SLICE_MAX;
            end = start;
        }
    }
    if end > start || out.is_empty() {
        out.push(start..end);
    }
    out
}

/// Prefixes for scatter/gather writes. Only these bytes need to be made
/// per slice. The video and tile data stay in their original buffers.
pub fn slice_header(seq: u64, index: u16, offset: u32, len: usize) -> [u8; HEADER_LEN + SLICE_FIXED] {
    let mut out = [0; HEADER_LEN + SLICE_FIXED];
    out[0] = Kind::Slice as u8;
    out[4..8].copy_from_slice(&((SLICE_FIXED + len) as u32).to_le_bytes());
    out[8..16].copy_from_slice(&seq.to_le_bytes());
    out[16..18].copy_from_slice(&index.to_le_bytes());
    out[20..24].copy_from_slice(&offset.to_le_bytes());
    out
}

pub fn hud_header(seq: u64, len: usize) -> [u8; HEADER_LEN + 8] {
    let mut out = [0; HEADER_LEN + 8];
    out[0] = Kind::Hud as u8;
    out[4..8].copy_from_slice(&((8 + len) as u32).to_le_bytes());
    out[8..].copy_from_slice(&seq.to_le_bytes());
    out
}

pub fn ping(id: u32, server_ns: u64) -> Vec<u8> {
    let mut out = message(Kind::Ping, 16);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&server_ns.to_le_bytes());
    out
}

/// A ping's id and the Mac's time in it.
pub fn parse_ping(p: &[u8]) -> Option<(u32, u64)> {
    (p.len() >= 16).then(|| (u32_at(p, 0), u64_at(p, 8)))
}

/// A message from the headset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FromApp {
    Hello { version: u16, caps: u16, display_hz: f32, client_ns: u64 },
    /// The whole frame is off the socket: its first byte and its last.
    Received { seq: u64, t_first_ns: u64, t_done_ns: u64 },
    /// The headset's clock at each stage, 0 where the frame never got there.
    Done { seq: u64, outcome: Outcome, t_queued_ns: u64, t_decoded_ns: u64, t_latched_ns: u64, t_display_ns: u64 },
    /// A frame was lost after `last_good`; `key` asks for a key picture
    /// (a refresh failed to decode).
    Recover { last_good: u64, key: bool },
    Pong { id: u32, server_ns: u64, client_recv_ns: u64, client_send_ns: u64 },
    Stats { fps: f32, display_hz: f32, displayed: u64, dropped: u64 },
}

/// The payload of a headset message of `kind`; `None` for an unknown kind
/// or a short payload (a longer one is read up to its fields: later
/// versions may append).
pub fn parse_from_app(kind: u8, p: &[u8]) -> Option<FromApp> {
    let need = |n: usize| (p.len() >= n).then_some(());
    Some(match Kind::from_u8(kind)? {
        Kind::AppHello => {
            need(16)?;
            FromApp::Hello { version: u16_at(p, 0), caps: u16_at(p, 2), display_hz: f32_at(p, 4), client_ns: u64_at(p, 8) }
        }
        Kind::Received => {
            need(24)?;
            FromApp::Received { seq: u64_at(p, 0), t_first_ns: u64_at(p, 8), t_done_ns: u64_at(p, 16) }
        }
        Kind::Done => {
            need(48)?;
            FromApp::Done {
                seq: u64_at(p, 0),
                outcome: Outcome::from_u8(p[8])?,
                t_queued_ns: u64_at(p, 16),
                t_decoded_ns: u64_at(p, 24),
                t_latched_ns: u64_at(p, 32),
                t_display_ns: u64_at(p, 40),
            }
        }
        Kind::Recover => {
            need(16)?;
            FromApp::Recover { last_good: u64_at(p, 0), key: p[8] != 0 }
        }
        Kind::Pong => {
            need(32)?;
            FromApp::Pong { id: u32_at(p, 0), server_ns: u64_at(p, 8), client_recv_ns: u64_at(p, 16), client_send_ns: u64_at(p, 24) }
        }
        Kind::Stats => {
            need(24)?;
            FromApp::Stats { fps: f32_at(p, 0), display_hz: f32_at(p, 4), displayed: u64_at(p, 8), dropped: u64_at(p, 16) }
        }
        _ => return None,
    })
}

/// The headset's messages as bytes: what the app writes (the tests' and
/// a Rust client's side).
pub fn encode_from_app(m: &FromApp) -> Vec<u8> {
    let (kind, mut body): (Kind, Vec<u8>) = match *m {
        FromApp::Hello { version, caps, display_hz, client_ns } => {
            let mut b = Vec::new();
            b.extend_from_slice(&version.to_le_bytes());
            b.extend_from_slice(&caps.to_le_bytes());
            b.extend_from_slice(&display_hz.to_le_bytes());
            b.extend_from_slice(&client_ns.to_le_bytes());
            (Kind::AppHello, b)
        }
        FromApp::Received { seq, t_first_ns, t_done_ns } => {
            (Kind::Received, [seq, t_first_ns, t_done_ns].iter().flat_map(|v| v.to_le_bytes()).collect())
        }
        FromApp::Done { seq, outcome, t_queued_ns, t_decoded_ns, t_latched_ns, t_display_ns } => {
            let mut b = seq.to_le_bytes().to_vec();
            b.push(outcome as u8);
            b.extend_from_slice(&[0; 7]);
            for v in [t_queued_ns, t_decoded_ns, t_latched_ns, t_display_ns] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (Kind::Done, b)
        }
        FromApp::Recover { last_good, key } => {
            let mut b = last_good.to_le_bytes().to_vec();
            b.push(key as u8);
            b.extend_from_slice(&[0; 7]);
            (Kind::Recover, b)
        }
        FromApp::Pong { id, server_ns, client_recv_ns, client_send_ns } => {
            let mut b = id.to_le_bytes().to_vec();
            b.extend_from_slice(&0u32.to_le_bytes());
            for v in [server_ns, client_recv_ns, client_send_ns] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            (Kind::Pong, b)
        }
        FromApp::Stats { fps, display_hz, displayed, dropped } => {
            let mut b = fps.to_le_bytes().to_vec();
            b.extend_from_slice(&display_hz.to_le_bytes());
            b.extend_from_slice(&displayed.to_le_bytes());
            b.extend_from_slice(&dropped.to_le_bytes());
            (Kind::Stats, b)
        }
    };
    let mut out = message(kind, body.len());
    out.append(&mut body);
    out
}

/// A stamped immersive unit taken apart for the wire: the bitstream with
/// the render record's and the HUD's SEI NALs cut out, the record, and the
/// HUD payload. Used to check the legacy elementary stream against the wire.
#[cfg(test)]
pub(crate) fn take_apart(au: &[u8], codec: Codec) -> (Vec<u8>, Option<RenderRecord>, Option<Vec<u8>>) {
    let record = crate::render_record::parse_sei(au, codec);
    let hud = crate::head_eyes::hud_tiles::parse_sei(au, codec);
    if record.is_none() && hud.is_none() {
        return (au.to_vec(), None, None);
    }
    let mut out = Vec::with_capacity(au.len());
    let mut seen_slice = false;
    for (begin, header, end) in crate::render_record::nals(au) {
        let ours = !seen_slice
            && header + codec.header_len() <= end
            && codec.is_sei(codec.nal_type(au[header]))
            && {
                let nal = &au[begin..end];
                crate::render_record::parse_sei(nal, codec).is_some()
                    || crate::head_eyes::hud_tiles::parse_sei(nal, codec).is_some()
            };
        if header < end && codec.is_slice(codec.nal_type(au[header])) {
            seen_slice = true;
        }
        if !ours {
            out.extend_from_slice(&au[begin..end]);
        }
    }
    (out, record, hud)
}

/// The Mac's estimate of the headset's clock: offset (headset minus Mac)
/// and round trip from `PING`/`PONG`, NTP's arithmetic, keeping the
/// sample of least round trip among the newest [`ClockSync::KEPT`]. Its
/// error is at most half that round trip.
#[derive(Debug, Default, Clone)]
pub struct ClockSync {
    samples: std::collections::VecDeque<(i64, u64)>,
}

impl ClockSync {
    pub const KEPT: usize = 16;

    /// One exchange: `t1` the Mac sent the ping, `t2` the headset got it,
    /// `t3` the headset answered, `t4` the Mac got the answer.
    pub fn add(&mut self, t1: u64, t2: u64, t3: u64, t4: u64) {
        let (t1, t2, t3, t4) = (t1 as i128, t2 as i128, t3 as i128, t4 as i128);
        let rtt = (t4 - t1) - (t3 - t2);
        if rtt < 0 || t3 < t2 {
            return;
        }
        let offset = ((t2 - t1) + (t3 - t4)) / 2;
        if self.samples.len() >= Self::KEPT {
            self.samples.pop_front();
        }
        self.samples.push_back((offset as i64, rtt as u64));
    }

    /// The best sample: `(offset ns, round trip ns)`.
    pub fn best(&self) -> Option<(i64, u64)> {
        self.samples.iter().copied().min_by_key(|&(_, rtt)| rtt)
    }

    /// A headset time on the Mac's clock.
    pub fn to_server(&self, client_ns: u64) -> Option<u64> {
        let (offset, _) = self.best()?;
        u64::try_from(client_ns as i128 - offset as i128).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// The same messages, byte for byte, as
    /// ship/platform/quest/test/eye_wire_test.c's `golden` builds and parses.
    #[test]
    fn golden_bytes_match_the_apps_test() {
        let f = Frame {
            seq: 7,
            frame_id: 0x0102,
            pose_id: 0x0304,
            epoch: 2,
            flags: FRAME_KEY | FRAME_HUD,
            slices: 1,
            bytes: 5,
            t_pose_ns: 10,
            t_encoded_ns: 20,
            t_sent_ns: 30,
            ltr_token: 9,
            record: vec![0xaa, 0xbb],
        };
        assert_eq!(
            hex(&frame(&f)),
            "020000004a000000\
             0700000000000000\
             0201000000000000\
             0403000000000000\
             02000000\
             0900\
             0100\
             05000000\
             0200\
             0000\
             0a00000000000000\
             1400000000000000\
             1e00000000000000\
             0900000000000000\
             aabb"
        );
        assert_eq!(parse_frame(&frame(&f)[HEADER_LEN..]), Some(f));
        assert_eq!(
            hex(&[&slice_header(7, 0, 0, 5)[..], &[0, 0, 0, 1, 0x26]].concat()),
            "0300000015000000070000000000000000000000000000000000000126"
        );
        assert_eq!(hex(&ping(3, 0x10)), "050000001000000003000000000000001000000000000000");
        let received = encode_from_app(&FromApp::Received { seq: 7, t_first_ns: 1, t_done_ns: 2 });
        assert_eq!(hex(&received), "8200000018000000070000000000000001000000000000000200000000000000");
    }

    #[test]
    fn every_app_message_round_trips() {
        let all = [
            FromApp::Hello { version: 1, caps: APP_CAP_MAIN10, display_hz: 72.0, client_ns: 5 },
            FromApp::Received { seq: 3, t_first_ns: 4, t_done_ns: 5 },
            FromApp::Done { seq: 3, outcome: Outcome::Stale, t_queued_ns: 1, t_decoded_ns: 2, t_latched_ns: 3, t_display_ns: 4 },
            FromApp::Recover { last_good: 9, key: true },
            FromApp::Pong { id: 2, server_ns: 100, client_recv_ns: 150, client_send_ns: 151 },
            FromApp::Stats { fps: 71.5, display_hz: 72.0, displayed: 10, dropped: 1 },
        ];
        for m in all {
            let bytes = encode_from_app(&m);
            let h = Header::parse(bytes[..HEADER_LEN].try_into().unwrap());
            assert_eq!(h.len as usize, bytes.len() - HEADER_LEN);
            assert_eq!(parse_from_app(h.kind, &bytes[HEADER_LEN..]), Some(m), "{m:?}");
        }
        assert_eq!(parse_from_app(Kind::Done as u8, &[0; 47]), None, "short");
        assert_eq!(parse_from_app(0x7f, &[]), None, "unknown kind");
    }

    #[test]
    fn slices_cover_the_unit_at_nal_boundaries_within_the_limit() {
        let mut au = vec![0, 0, 0, 1, 0x46, 0x01, 0x50];
        au.extend_from_slice(&[0, 0, 0, 1, 0x26, 0x01]);
        au.extend(std::iter::repeat_n(0x55u8, SLICE_MAX * 2 + 10));
        au.extend_from_slice(&[0, 0, 0, 1, 0x02, 0x01, 0xd0]);
        let ranges = slice_ranges(&au);
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, au.len());
        for w in ranges.windows(2) {
            assert_eq!(w[0].end, w[1].start, "contiguous");
        }
        assert!(ranges.iter().all(|r| r.len() <= SLICE_MAX && !r.is_empty()));
        // The long NAL is cut at the limit; its tail shares a slice with the next NAL.
        assert_eq!(ranges.len(), 4);
        assert_eq!(ranges[0], 0..7, "the delimiter alone: the slice NAL does not fit beside it");
        assert_eq!(slice_ranges(&[]), vec![0..0]);
        assert_eq!(slice_ranges(&au[..13]), vec![0..13], "small NALs share a slice");
    }

    #[test]
    fn a_stamped_unit_comes_apart_into_its_bitstream_record_and_hud() {
        use crate::render_record::{RenderRecord, insert_sei};
        let bare = vec![0, 0, 0, 1, 0x46, 0x01, 0x50, 0, 0, 0, 1, 0x26, 0x01, 0xaf, 0x00, 0x00, 0x03, 0x01];
        let record = RenderRecord { frame_id: 33, hud: true, ..Default::default() };
        let payload = vec![1, 0, 0, 0];
        let stamped = insert_sei(&crate::head_eyes::hud_tiles::insert_sei(&bare, &payload, Codec::Hevc), &record, Codec::Hevc);
        assert!(stamped.len() > bare.len());
        let (au, got, hud) = take_apart(&stamped, Codec::Hevc);
        assert_eq!(au, bare);
        assert_eq!(got.map(|r| r.frame_id), Some(33));
        assert_eq!(hud, Some(payload));
        let (au, got, hud) = take_apart(&bare, Codec::Hevc);
        assert_eq!((au, got, hud), (bare, None, None));
    }

    #[test]
    fn the_clock_keeps_the_offset_of_the_least_round_trip() {
        let mut c = ClockSync::default();
        // Headset 1_000_000 ns ahead; a 2 ms round trip, symmetric.
        c.add(10_000_000, 12_000_000, 12_000_000, 12_000_000);
        assert_eq!(c.best(), Some((1_000_000, 2_000_000)));
        // A slow, lopsided exchange does not replace it.
        c.add(20_000_000, 29_000_000, 29_000_000, 30_000_000);
        assert_eq!(c.best(), Some((1_000_000, 2_000_000)));
        assert_eq!(c.to_server(5_000_000), Some(4_000_000));
        // Nonsense (answered before asked) is refused.
        c.add(10, 5, 4, 11);
        assert_eq!(c.samples.len(), 2);
    }
}
