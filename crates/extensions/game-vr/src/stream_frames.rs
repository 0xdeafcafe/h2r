//! Every eye frame by itself, for `vr.stream.frames`
//! (`agent_proto_vr::frames`; docs/extensions/game/vr-head-look.md, "One
//! frame at a time").
//!
//! A row is begun when the readback hands a frame over ([`begin`]) and is
//! filled in by whoever has the frame next: the encoder's thread, the sender,
//! and the headset's own reports. A frame somebody lets go says who
//! ([`gone`]). A row is answered with once its end is known, so a reader that
//! asks for the rows after the last one it had never misses what was still to
//! come; one nobody reports on is given a second after it was sent.
//!
//! Only the rows and their numbers are kept here. The stream's own figures are
//! `head_eyes::latency` and `stream_perf`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use agent_proto_vr::{VrFrameEnd, VrFrameRow, VrStreamFramesReply};
use timeline::host_clock::Instant;

/// The rows kept: 28 s at 72 a second.
const KEPT: usize = 2048;
/// The most and the usual one answer gives.
const MOST: usize = 2048;
const USUAL: usize = 512;
/// A frame with no end this long after it was sent, or after it was handed
/// over and never sent, gets none.
const WAITED: Duration = Duration::from_secs(1);

struct Held {
    row: VrFrameRow,
    pose: Instant,
    /// When its last stamp was made: what [`WAITED`] counts from.
    touched: Instant,
}

/// What the client says of itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Client {
    /// It reports on each frame (the eye wire).
    reports: bool,
    refresh_hz: Option<f32>,
    rtt_ms: Option<f32>,
}

struct Rows {
    held: VecDeque<Held>,
    /// The number the last row has.
    last: u64,
    client: Client,
}

static ROWS: Mutex<Rows> = Mutex::new(Rows::new());

fn rows() -> std::sync::MutexGuard<'static, Rows> {
    ROWS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds from `from` to `to`, 0 when `to` is the earlier.
fn ms(from: Instant, to: Instant) -> f32 {
    to.saturating_duration_since(from).as_secs_f32() * 1e3
}

impl Rows {
    const fn new() -> Self {
        Self { held: VecDeque::new(), last: 0, client: Client { reports: false, refresh_hz: None, rtt_ms: None } }
    }

    fn begin(&mut self, mut row: VrFrameRow, pose: Instant, now: Instant) {
        if self.held.len() >= KEPT {
            self.held.pop_front();
        }
        self.last += 1;
        row.n = self.last;
        self.held.push_back(Held { row, pose, touched: now });
    }

    /// Fills in the row of `frame`, which is among the newest.
    fn fill(&mut self, frame: u64, now: Instant, fill: impl FnOnce(&mut VrFrameRow, Instant)) {
        if let Some(h) = self.held.iter_mut().rev().find(|h| h.row.frame == frame) {
            fill(&mut h.row, h.pose);
            h.touched = now;
        }
    }

    /// Nothing more will be said of it.
    fn settled(&self, h: &Held, now: Instant) -> bool {
        h.row.end.is_some() || (h.row.sent.is_some() && !self.client.reports) || now.saturating_duration_since(h.touched) >= WAITED
    }

    fn since(&self, since: Option<u64>, limit: usize, now: Instant) -> VrStreamFramesReply {
        let oldest = self.held.front().map_or(self.last + 1, |h| h.row.n);
        // A reader of another run's numbers starts over.
        let since = since.filter(|s| *s <= self.last);
        let missed = since.map_or(0, |s| oldest.saturating_sub(s + 1));
        let after = since.unwrap_or(0);
        let frames: Vec<VrFrameRow> =
            self.held.iter().filter(|h| h.row.n > after).take_while(|h| self.settled(h, now)).take(limit).map(|h| h.row).collect();
        let next = frames.last().map_or(after.max(oldest - 1), |r| r.n);
        VrStreamFramesReply { refresh_hz: self.client.refresh_hz, clock_rtt_ms: self.client.rtt_ms, frames, next, missed, ..Default::default() }
    }
}

/// The number the newest row has.
pub fn last() -> u64 {
    rows().last
}

/// A frame handed over to the encoder with the stamps it has so far.
pub(crate) fn begin(frame: u64, pose_id: u64, pose: Instant, drawn: Option<Instant>, read: crate::head_eyes::ReadStamps, fed: Instant) {
    let since = |at: Option<Instant>| at.map(|at| ms(pose, at));
    let row = VrFrameRow {
        frame,
        pose: pose_id,
        at_ms: crate::head_eyes::clock_ms(pose),
        drawn: since(drawn),
        submitted: since(read.submitted),
        gpu_done: since(read.gpu_done),
        mapped: since(read.mapped),
        fed: since(Some(fed)),
        ..VrFrameRow::default()
    };
    rows().begin(row, pose, fed);
}

/// The encoder took it.
#[cfg_attr(not(all(feature = "head-eyes", target_os = "macos")), allow(dead_code))]
pub fn encoder_in(frame: u64, now: Instant) {
    rows().fill(frame, now, |r, pose| r.encoder_in = Some(ms(pose, now)));
}

pub fn encoded(frame: u64, now: Instant) {
    rows().fill(frame, now, |r, pose| r.encoded = Some(ms(pose, now)));
}

/// It is about to be written: the rate the encoder holds, and the frames on
/// their way with no receipt.
pub fn going(frame: u64, rate_mbps: u32, in_flight: usize) {
    let now = Instant::now();
    rows().fill(frame, now, |r, _| {
        r.rate_mbps = Some(rate_mbps);
        r.in_flight = Some(in_flight as u32);
    });
}

/// All of it is written.
pub fn sent(frame: u64, bytes: u64, key: bool, refresh: bool) {
    let now = Instant::now();
    rows().fill(frame, now, |r, pose| {
        r.sent = Some(ms(pose, now));
        (r.bytes, r.key, r.refresh) = (bytes, key, refresh);
    });
}

/// It was let go before it was sent.
pub fn gone(frame: u64, end: VrFrameEnd) {
    if frame != 0 {
        rows().fill(frame, Instant::now(), |r, _| r.end = Some(end));
    }
}

/// The headset read all of it, at `at` on this machine's clock.
pub fn received(frame: u64, at: Instant) {
    rows().fill(frame, Instant::now(), |r, pose| r.received = Some(ms(pose, at)));
}

/// What the headset said of a frame it is done with. The stamps are `None`
/// where the frame never got there, or while the clocks are not matched.
pub fn done(frame: u64, end: VrFrameEnd, [queued, decoded, displayed]: [Option<Instant>; 3], pose_to_photon_ms: Option<f32>) {
    rows().fill(frame, Instant::now(), |r, pose| {
        let since = |at: Option<Instant>| at.map(|at| ms(pose, at));
        (r.queued, r.decoded, r.displayed) = (since(queued), since(decoded), since(displayed));
        r.pose_to_photon_ms = pose_to_photon_ms;
        r.end = Some(end);
    });
}

/// A client that reports on each frame took the stream, or left it.
pub fn reporting(on: bool) {
    rows().client = Client { reports: on, ..Client::default() };
}

pub fn refresh(hz: f32) {
    if hz.is_finite() && hz > 0.0 {
        rows().client.refresh_hz = Some(hz);
    }
}

pub fn clock(rtt_ms: Option<f32>) {
    rows().client.rtt_ms = rtt_ms;
}

/// `vr.stream.frames`.
pub fn read(since: Option<u64>, limit: Option<usize>) -> VrStreamFramesReply {
    let limit = limit.unwrap_or(USUAL).clamp(1, MOST);
    VrStreamFramesReply {
        active: crate::head_eyes::wants(),
        stand_in: crate::stand_in::running(),
        ..rows().since(since, limit, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn with(frames: std::ops::RangeInclusive<u64>, now: Instant) -> Rows {
        let mut rows = Rows::new();
        rows.client.reports = true;
        for frame in frames {
            rows.begin(VrFrameRow { frame, ..Default::default() }, now, now);
        }
        rows
    }

    #[test]
    fn a_row_is_given_once_its_end_is_known_and_in_order() {
        let now = Instant::now();
        let mut rows = with(10..=13, now);
        rows.fill(11, now, |r, _| r.end = Some(VrFrameEnd::Shown));
        assert!(rows.since(None, 9, now).frames.is_empty(), "10 is still on its way");
        rows.fill(10, now, |r, _| r.end = Some(VrFrameEnd::Replaced));
        let got = rows.since(None, 9, now);
        assert_eq!(got.frames.iter().map(|r| r.frame).collect::<Vec<_>>(), [10, 11]);
        assert_eq!((got.next, got.missed), (2, 0));
        assert_eq!(rows.since(Some(2), 9, now).next, 2, "nothing new");
        let late = rows.since(Some(2), 9, now + WAITED);
        assert_eq!(late.frames.len(), 2, "one nobody reports on is given all the same");
        assert_eq!(late.frames[0].end, None);
        assert_eq!(rows.since(None, 1, now).frames.len(), 1);
    }

    #[test]
    fn a_client_that_reports_nothing_settles_a_frame_when_it_is_sent() {
        let now = Instant::now();
        let mut rows = with(1..=2, now);
        rows.client.reports = false;
        rows.fill(1, now, |r, pose| r.sent = Some(ms(pose, now + MS * 9)));
        let got = rows.since(None, 9, now);
        assert_eq!(got.frames.len(), 1);
        assert_eq!(got.frames[0].sent, Some(9.0));
    }

    #[test]
    fn a_reader_is_told_what_it_missed_and_another_runs_numbers_start_over() {
        let now = Instant::now();
        let rows = with(1..=KEPT as u64 + 100, now);
        let got = rows.since(Some(50), 4, now + WAITED);
        assert_eq!((got.missed, got.frames[0].n), (50, 101));
        let over = rows.since(Some(1 << 40), 1, now + WAITED);
        assert_eq!((over.missed, over.frames[0].n), (0, 101));
        assert_eq!(Rows::new().since(None, 9, now).next, 0);
    }
}
