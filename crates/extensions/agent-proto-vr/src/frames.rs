//! `vr.stream.frames`: every eye frame by itself, from the pose it was drawn
//! from to the picture in the headset, and the arithmetic that says which
//! pictures came late and what made them late
//! (docs/extensions/game/vr-head-look.md, "One frame at a time").
//!
//! The windows of `vr.stream.metrics` say how the stream does over a second;
//! these rows say what happened to one frame. A stamp a frame has not got is
//! `None`, never zero: a build with no zero-copy route has no `mapped`, and a
//! client that reports nothing leaves the headset's four out.
//!
//! [`judged`] is pure, so Studio, `h2 agent` and a test read the same frames
//! the same way.
use serde::{Deserialize, Serialize};

/// `vr.stream.frames`: the frames after `since`, oldest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrStreamFramesParams {
    /// The [`VrFrameRow::n`] last read; left out, the oldest frame kept.
    pub since: Option<u64>,
    /// The most rows to answer with (default 512, at most 2048).
    pub limit: Option<usize>,
}

/// How a frame ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrFrameEnd {
    /// The headset showed it.
    Shown,
    /// The headset decoded it, and a newer picture was ready before it was
    /// shown.
    Superseded,
    /// The headset's decoder had no room for it.
    Busy,
    /// The headset's decoder refused it.
    Refused,
    /// The headset let it go while it waited for a picture that needs no
    /// other, after a loss.
    Skipped,
    /// A newer frame took its place while it waited for the encoder.
    Replaced,
    /// The Mac let it go: the frames waiting to be sent were too old.
    TooOld,
    /// The Mac let it go: it needs a frame that was never sent.
    Orphaned,
}

impl VrFrameEnd {
    /// Whether it was seen.
    pub fn shown(self) -> bool {
        self == Self::Shown
    }

    /// Who let it go.
    pub fn lane(self) -> VrLane {
        match self {
            Self::Replaced => VrLane::Encoder,
            Self::TooOld | Self::Orphaned => VrLane::Network,
            Self::Shown | Self::Superseded | Self::Busy | Self::Refused | Self::Skipped => VrLane::Headset,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Shown => "Shown",
            Self::Superseded => "Decoded, and a newer picture was ready first",
            Self::Busy => "The headset's decoder had no room for it",
            Self::Refused => "The headset's decoder refused it",
            Self::Skipped => "Let go by the headset while it waited for a whole picture after a loss",
            Self::Replaced => "A newer frame took its place while it waited for the encoder",
            Self::TooOld => "Let go by the Mac: it had waited too long to be sent",
            Self::Orphaned => "Let go by the Mac: it needs a frame that was never sent",
        }
    }
}

/// One eye frame. Every stage is milliseconds after the game received the
/// frame's pose; the headset's own are brought onto the Mac's clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrFrameRow {
    /// The row's number: one more for each, so a reader knows what it missed.
    pub n: u64,
    /// The render record's frame id, and its pose's.
    pub frame: u64,
    pub pose: u64,
    /// When the pose was received, milliseconds on the stream's clock.
    pub at_ms: f64,
    /// A key picture, or a refresh from a kept reference after a loss.
    pub key: bool,
    pub refresh: bool,
    /// The encoded bytes; 0 for a frame that was never encoded.
    pub bytes: u64,
    /// The renderer took the pose for the eyes.
    pub drawn: Option<f32>,
    /// Both eyes and the conversion were handed to the GPU.
    pub submitted: Option<f32>,
    pub gpu_done: Option<f32>,
    pub mapped: Option<f32>,
    /// The frame reached the encoder's inbox.
    pub fed: Option<f32>,
    /// The encoder took it.
    pub encoder_in: Option<f32>,
    pub encoded: Option<f32>,
    /// All of it was written to the socket.
    pub sent: Option<f32>,
    /// All of it was read by the headset.
    pub received: Option<f32>,
    /// The headset's decoder took it.
    pub queued: Option<f32>,
    pub decoded: Option<f32>,
    /// When the headset's panel showed it.
    pub displayed: Option<f32>,
    /// How it ended; `None` for one that was sent and not reported on.
    pub end: Option<VrFrameEnd>,
    /// From the pose's own time to the panel, on the headset's clock alone.
    pub pose_to_photon_ms: Option<f32>,
    /// The rate the encoder was told to hold, and the frames on the way
    /// without a receipt, when it was sent.
    pub rate_mbps: Option<u32>,
    pub in_flight: Option<u32>,
}

/// `vr.stream.frames`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStreamFramesReply {
    /// A client takes the stream now.
    pub active: bool,
    /// The client is the game's own stand-in (`vr.stream.measure`): its
    /// `received` to `displayed` are what it was told to pretend.
    pub stand_in: bool,
    /// The headset's refresh, as it said it.
    pub refresh_hz: Option<f32>,
    /// The round trip of the exchange the clocks were matched with: the
    /// headset's stamps are out by half of it at most. `None` until one.
    pub clock_rtt_ms: Option<f32>,
    /// Oldest first. A frame is given once its end is known, or a second
    /// after it was sent.
    pub frames: Vec<VrFrameRow>,
    /// What to send as `since` next.
    pub next: u64,
    /// Rows after `since` that were dropped before this read.
    pub missed: u64,
}

/// Who has the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrLane {
    Game,
    Encoder,
    Network,
    Headset,
}

impl VrLane {
    pub const ALL: [VrLane; 4] = [Self::Game, Self::Encoder, Self::Network, Self::Headset];

    pub fn name(self) -> &'static str {
        match self {
            Self::Game => "Game",
            Self::Encoder => "Encoder",
            Self::Network => "Network",
            Self::Headset => "Headset",
        }
    }
}

/// What is done to a frame, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrHop {
    Pose,
    Record,
    Gpu,
    Readback,
    Handover,
    EncodeWait,
    Encode,
    Send,
    Link,
    DecodeWait,
    Decode,
    Display,
}

impl VrHop {
    pub const ALL: [VrHop; 12] = [
        Self::Pose,
        Self::Record,
        Self::Gpu,
        Self::Readback,
        Self::Handover,
        Self::EncodeWait,
        Self::Encode,
        Self::Send,
        Self::Link,
        Self::DecodeWait,
        Self::Decode,
        Self::Display,
    ];

    pub fn lane(self) -> VrLane {
        match self {
            Self::Pose | Self::Record | Self::Gpu | Self::Readback | Self::Handover => VrLane::Game,
            Self::EncodeWait | Self::Encode => VrLane::Encoder,
            Self::Send | Self::Link => VrLane::Network,
            Self::DecodeWait | Self::Decode | Self::Display => VrLane::Headset,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pose => "Wait to draw",
            Self::Record => "Draw both eyes",
            Self::Gpu => "GPU",
            Self::Readback => "Read back",
            Self::Handover => "Hand over",
            Self::EncodeWait => "Wait for the encoder",
            Self::Encode => "Encode",
            Self::Send => "Send",
            Self::Link => "On the way",
            Self::DecodeWait => "Wait for the decoder",
            Self::Decode => "Decode",
            Self::Display => "Wait for the panel",
        }
    }

    pub fn does(self) -> &'static str {
        match self {
            Self::Pose => "From the head's position arriving to the game drawing with it",
            Self::Record => "The game's own work on both eyes, until the GPU has all of it",
            Self::Gpu => "The GPU draws both eyes and turns them into the encoder's colours",
            Self::Readback => "The picture is copied out of the GPU. Nothing when the GPU writes to the encoder's own memory",
            Self::Handover => "The finished picture is given to the encoder's thread",
            Self::EncodeWait => "The picture waits until the one before it is encoded and sent",
            Self::Encode => "The Mac's video encoder works on it",
            Self::Send => "It waits for room on the way to the headset and is written out",
            Self::Link => "It crosses the cable or the network",
            Self::DecodeWait => "The headset has it, and its decoder has no room yet",
            Self::Decode => "The headset's video decoder works on it",
            Self::Display => "The picture is ready and waits for the panel's next refresh",
        }
    }

    /// The stamp the hop ends on.
    fn end(self, f: &VrFrameRow) -> Option<f32> {
        match self {
            Self::Pose => f.drawn,
            Self::Record => f.submitted,
            Self::Gpu => f.gpu_done,
            Self::Readback => f.mapped,
            Self::Handover => f.fed,
            Self::EncodeWait => f.encoder_in,
            Self::Encode => f.encoded,
            Self::Send => f.sent,
            Self::Link => f.received,
            Self::DecodeWait => f.queued,
            Self::Decode => f.decoded,
            Self::Display => f.displayed,
        }
    }
}

/// A hop of one frame, milliseconds after its pose arrived.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct VrSpan {
    pub hop: VrHop,
    pub from: f32,
    pub to: f32,
}

impl VrSpan {
    pub fn ms(&self) -> f32 {
        self.to - self.from
    }
}

impl VrFrameRow {
    /// The hops the frame has a stamp for, end to end. A stamp a hair before
    /// the one ahead of it (two clocks, or a callback seen late) is held to
    /// it, so no hop runs backwards.
    pub fn spans(&self) -> Vec<VrSpan> {
        let mut from = 0.0_f32;
        VrHop::ALL
            .into_iter()
            .filter_map(|hop| {
                let to = hop.end(self)?.max(from);
                let span = VrSpan { hop, from, to };
                from = to;
                Some(span)
            })
            .collect()
    }

    /// How long `hop` took, when both its ends are known.
    pub fn hop_ms(&self, hop: VrHop) -> Option<f32> {
        self.spans().into_iter().find(|s| s.hop == hop).map(|s| s.ms())
    }

    /// How long `lane` had the frame.
    pub fn lane_ms(&self, lane: VrLane) -> Option<f32> {
        let mut spans = self.spans().into_iter().filter(|s| s.hop.lane() == lane).map(|s| s.ms()).peekable();
        spans.peek()?;
        Some(spans.sum())
    }

    /// The last stamp it has.
    pub fn last(&self) -> f32 {
        self.spans().last().map_or(0.0, |s| s.to)
    }
}

/// Where the pictures' times are taken. Only [`Panel`](Self::Panel) is what
/// an eye sees; the others are the nearest thing the client reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrSeenAt {
    Panel,
    Headset,
    #[default]
    Socket,
}

impl VrSeenAt {
    fn hop(self) -> VrHop {
        match self {
            Self::Panel => VrHop::Display,
            Self::Headset => VrHop::Link,
            Self::Socket => VrHop::Send,
        }
    }

    /// When the picture of `row` was seen, on the stream's clock; `None` for
    /// one that never was.
    pub fn time(self, row: &VrFrameRow) -> Option<f64> {
        let end = self.hop().end(row).filter(|_| row.end.is_none_or(VrFrameEnd::shown))?;
        Some(row.at_ms + f64::from(end))
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Panel => "at the headset's panel",
            Self::Headset => "as they reached the headset",
            Self::Socket => "as they left the Mac: this client does not say when it shows one",
        }
    }
}

/// What made a picture late.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "why")]
pub enum VrWhy {
    /// Frames that would have filled the gap were let go: how the last of
    /// them ended, and how many.
    LetGo { end: VrFrameEnd, frames: usize },
    /// The gap opened in `hop`: how long the frame was in it, and how long
    /// the frames here are as a rule.
    Held { hop: VrHop, ms: f32, usual: f32 },
    /// The game began no frame for `ms`. `most` is the part of the game's
    /// own work that takes the longest as a rule.
    NoFrame { ms: f32, most: Option<(VrHop, f32)> },
    /// The stamps do not say.
    Unknown,
}

impl VrWhy {
    pub fn lane(&self) -> Option<VrLane> {
        match self {
            Self::LetGo { end, .. } => Some(end.lane()),
            Self::Held { hop, .. } => Some(hop.lane()),
            Self::NoFrame { .. } => Some(VrLane::Game),
            Self::Unknown => None,
        }
    }

    /// One plain sentence.
    pub fn words(&self) -> String {
        match self {
            Self::LetGo { end, frames: 1 } => format!("The frame before it was lost. {}", end.words()),
            Self::LetGo { end, frames } => format!("{frames} frames before it were lost. The last: {}", lower(end.words())),
            Self::Held { hop, ms, usual } => {
                format!("{}: {} took {ms:.1} ms, {usual:.1} as a rule", hop.lane().name(), lower(hop.name()))
            }
            Self::NoFrame { ms, most: Some((hop, usual)) } => {
                format!("Game: no frame was begun for {ms:.1} ms. Its longest part is {}, {usual:.1} ms", lower(hop.name()))
            }
            Self::NoFrame { ms, most: None } => format!("Game: no frame was begun for {ms:.1} ms"),
            Self::Unknown => "The frame's times do not say why".to_owned(),
        }
    }
}

/// `words` as they read inside a sentence; an initialism keeps its capitals.
fn lower(words: &str) -> String {
    let mut letters = words.chars();
    match (letters.next(), letters.clone().next()) {
        (Some(a), Some(b)) if a.is_uppercase() && !b.is_uppercase() => a.to_lowercase().chain(letters).collect(),
        _ => words.to_owned(),
    }
}

/// A picture that came after a refresh had gone by without one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct VrLate {
    /// The row that came late.
    pub n: u64,
    pub frame: u64,
    /// Since the picture before it.
    pub gap_ms: f32,
    /// Refreshes that showed the old picture again.
    pub missed: u32,
    #[serde(flatten)]
    pub why: VrWhy,
}

/// Some frames, judged.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VrJudged {
    pub at: VrSeenAt,
    /// The pictures seen, and the refreshes the same time held.
    pub pictures: usize,
    pub refreshes: u32,
    pub late: Vec<VrLate>,
    /// The middle time each hop took, of the hops any frame has.
    pub usual: Vec<(VrHop, f32)>,
}

impl VrJudged {
    /// Refreshes that showed an old picture, by who was behind.
    pub fn missed_by(&self, lane: VrLane) -> u32 {
        self.late.iter().filter(|l| l.why.lane() == Some(lane)).map(|l| l.missed).sum()
    }

    pub fn missed(&self) -> u32 {
        self.late.iter().map(|l| l.missed).sum()
    }

    pub fn late_at(&self, n: u64) -> Option<&VrLate> {
        self.late.iter().find(|l| l.n == n)
    }

    pub fn usual_ms(&self, hop: VrHop) -> Option<f32> {
        self.usual.iter().find(|(h, _)| *h == hop).map(|(_, ms)| *ms)
    }
}

fn middle(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    crate::quantile(&values, 0.5)
}

/// Which pictures of `rows` came late at `refresh_hz`, and why.
///
/// A picture is late when a refresh passed between it and the one before it
/// (over one and a half refreshes, as the panel's own times jitter). The why:
///
/// 1. a frame between the two that was let go is the reason (one the headset
///    decoded and passed over only when the gap opened at the panel);
/// 2. else the two frames are followed back from the panel, stamp by stamp:
///    the gap is there until the hop where most of it opened, and that hop
///    held the frame;
/// 3. else the gap was there before the first stamp: the game began no frame.
pub fn judged(rows: &[VrFrameRow], refresh_hz: f32) -> VrJudged {
    let at = if rows.iter().any(|r| r.displayed.is_some()) {
        VrSeenAt::Panel
    } else if rows.iter().any(|r| r.received.is_some()) {
        VrSeenAt::Headset
    } else {
        VrSeenAt::Socket
    };
    let usual: Vec<(VrHop, f32)> =
        VrHop::ALL.into_iter().filter_map(|hop| Some((hop, middle(rows.iter().filter_map(|r| r.hop_ms(hop)).collect())?))).collect();
    let mut out = VrJudged { at, usual, ..VrJudged::default() };
    if !(refresh_hz.is_finite() && refresh_hz > 0.0) {
        return out;
    }
    let refresh = 1000.0 / refresh_hz;
    let mut before: Option<(usize, f64)> = None;
    let mut first = None;
    for (i, r) in rows.iter().enumerate() {
        let Some(time) = at.time(r) else { continue };
        out.pictures += 1;
        first.get_or_insert(time);
        let Some((b, was)) = before.replace((i, time)) else { continue };
        // Rows a reader missed say nothing of the time between.
        if rows[b..=i].windows(2).any(|w| w[1].n != w[0].n + 1) {
            continue;
        }
        let gap = (time - was) as f32;
        if gap <= refresh * 1.5 {
            continue;
        }
        let missed = ((gap / refresh).round() as u32).saturating_sub(1).max(1);
        out.late.push(VrLate { n: r.n, frame: r.frame, gap_ms: gap, missed, why: why(rows, b, i, at, [refresh, gap - refresh], &out.usual) });
    }
    if let (Some(first), Some((_, last))) = (first, before) {
        out.refreshes = ((last - first) as f32 / refresh).round() as u32 + 1;
    }
    out
}

/// Why the picture of row `late` came `over` milliseconds past a refresh
/// after row `before`'s ([`judged`]'s three steps).
fn why(rows: &[VrFrameRow], before: usize, late: usize, at: VrSeenAt, [refresh, over]: [f32; 2], usual: &[(VrHop, f32)]) -> VrWhy {
    let lost: Vec<VrFrameEnd> =
        rows[before + 1..late].iter().filter_map(|r| r.end).filter(|e| !matches!(e, VrFrameEnd::Shown | VrFrameEnd::Superseded)).collect();
    if let Some(end) = lost.last() {
        return VrWhy::LetGo { end: *end, frames: lost.len() };
    }
    let row = &rows[late];
    let newest = |time: &dyn Fn(&VrFrameRow) -> Option<f64>| rows[before..late].iter().filter_map(time).max_by(f64::total_cmp);
    let open = |gap: f64| gap as f32 - refresh >= over * 0.5;
    let begun = newest(&|r| Some(r.at_ms)).map_or(0.0, |was| row.at_ms - was);
    let mut held = None;
    let mut to_the_start = true;
    for hop in VrHop::ALL.into_iter().rev().filter(|h| *h <= at.hop()) {
        let time = |r: &VrFrameRow| Some(r.at_ms + f64::from(hop.end(r)?));
        let (Some(mine), Some(was)) = (time(row), newest(&time)) else { continue };
        if !open(mine - was) {
            to_the_start = false;
            break;
        }
        held = Some(hop);
    }
    if to_the_start && open(begun) {
        let work = usual.iter().filter(|(h, _)| h.lane() == VrLane::Game && *h != VrHop::Pose).copied();
        return VrWhy::NoFrame { ms: begun as f32, most: work.max_by(|a, b| a.1.total_cmp(&b.1)) };
    }
    let newer = rows[before + 1..late].iter().filter(|r| r.end == Some(VrFrameEnd::Superseded)).count();
    if newer > 0 && held == Some(VrHop::Display) {
        return VrWhy::LetGo { end: VrFrameEnd::Superseded, frames: newer };
    }
    let known = |hop: VrHop| usual.iter().find(|(h, _)| *h == hop).map(|(_, ms)| *ms);
    held.and_then(|hop| Some(VrWhy::Held { hop, ms: row.hop_ms(hop)?, usual: known(hop)? })).unwrap_or(VrWhy::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: f32 = 72.0;
    const REFRESH: f64 = 1000.0 / 72.0;

    /// Frame `n` on time: 2 to draw, 8 on the GPU, 9 to encode, 5 on the
    /// way, 8 to decode, 6 to the panel.
    fn row(n: u64) -> VrFrameRow {
        VrFrameRow {
            n,
            frame: 100 + n,
            pose: 200 + n,
            at_ms: n as f64 * REFRESH,
            bytes: 200_000,
            drawn: Some(1.0),
            submitted: Some(3.0),
            gpu_done: Some(11.0),
            fed: Some(12.0),
            encoder_in: Some(12.5),
            encoded: Some(21.5),
            sent: Some(22.0),
            received: Some(27.0),
            queued: Some(28.0),
            decoded: Some(36.0),
            displayed: Some(42.0),
            end: Some(VrFrameEnd::Shown),
            ..VrFrameRow::default()
        }
    }

    /// Every stamp from `hop` on, `ms` later.
    fn push(mut r: VrFrameRow, hop: VrHop, ms: f32) -> VrFrameRow {
        let stamps = [
            (VrHop::Pose, &mut r.drawn),
            (VrHop::Record, &mut r.submitted),
            (VrHop::Gpu, &mut r.gpu_done),
            (VrHop::Readback, &mut r.mapped),
            (VrHop::Handover, &mut r.fed),
            (VrHop::EncodeWait, &mut r.encoder_in),
            (VrHop::Encode, &mut r.encoded),
            (VrHop::Send, &mut r.sent),
            (VrHop::Link, &mut r.received),
            (VrHop::DecodeWait, &mut r.queued),
            (VrHop::Decode, &mut r.decoded),
            (VrHop::Display, &mut r.displayed),
        ];
        for (at, stamp) in stamps {
            if at >= hop {
                *stamp = stamp.map(|v| v + ms);
            }
        }
        r
    }

    #[test]
    fn a_frame_on_time_is_not_late_and_its_hops_meet() {
        let rows: Vec<VrFrameRow> = (1..=72).map(row).collect();
        let j = judged(&rows, HZ);
        assert_eq!((j.at, j.pictures, j.refreshes, j.late.len()), (VrSeenAt::Panel, 72, 72, 0));
        assert_eq!(j.usual_ms(VrHop::Encode), Some(9.0));
        assert_eq!(j.usual_ms(VrHop::Readback), None, "no frame has that stamp");
        let spans = rows[0].spans();
        assert!(spans.windows(2).all(|w| w[0].to == w[1].from));
        assert_eq!(rows[0].lane_ms(VrLane::Headset), Some(15.0));
        assert_eq!(rows[0].last(), 42.0);
    }

    #[test]
    fn the_hop_that_opened_the_gap_is_named() {
        for hop in [VrHop::Gpu, VrHop::Encode, VrHop::Link, VrHop::Decode, VrHop::Display] {
            let mut rows: Vec<VrFrameRow> = (1..=20).map(row).collect();
            rows[10] = push(rows[10], hop, 30.0);
            // Those behind it wait their turn: they come together after it.
            for n in 11..13 {
                rows[n] = push(rows[n], hop, 30.0 - (n - 10) as f32 * REFRESH as f32);
            }
            let j = judged(&rows, HZ);
            assert_eq!(j.late.len(), 1, "{hop:?}");
            assert_eq!((j.late[0].n, j.late[0].missed), (11, 2));
            let VrWhy::Held { hop: said, ms, usual } = j.late[0].why else { panic!("{:?}", j.late[0].why) };
            assert_eq!(said, hop);
            assert!((ms - usual - 30.0).abs() < 1e-3);
            assert_eq!(j.missed_by(hop.lane()), 2);
        }
    }

    #[test]
    fn a_game_that_begins_no_frame_is_the_reason_whatever_follows() {
        // Every third refresh: the picture is steady, and always late.
        let rows: Vec<VrFrameRow> = (1..=20).map(|n| VrFrameRow { at_ms: n as f64 * REFRESH * 3.0, ..row(n) }).collect();
        let j = judged(&rows, HZ);
        assert_eq!(j.late.len(), 19);
        assert_eq!(j.missed(), 38);
        let VrWhy::NoFrame { ms, most } = j.late[0].why else { panic!("{:?}", j.late[0].why) };
        assert!((ms - 41.67).abs() < 0.01);
        assert_eq!(most, Some((VrHop::Gpu, 8.0)));
        assert!(j.late[0].why.words().ends_with("Its longest part is GPU, 8.0 ms"));
    }

    #[test]
    fn a_frame_let_go_is_the_reason() {
        let mut rows: Vec<VrFrameRow> = (1..=20).map(row).collect();
        let gone = |r: VrFrameRow, end| VrFrameRow { displayed: None, end: Some(end), ..r };
        rows[5] = gone(rows[5], VrFrameEnd::Busy);
        rows[6] = gone(rows[6], VrFrameEnd::Skipped);
        rows[12] = gone(rows[12], VrFrameEnd::Superseded);
        let j = judged(&rows, HZ);
        assert_eq!(j.late.len(), 2);
        assert_eq!(j.late[0].why, VrWhy::LetGo { end: VrFrameEnd::Skipped, frames: 2 });
        assert_eq!(j.late[0].why.lane(), Some(VrLane::Headset));
        assert_eq!(j.late[1].why, VrWhy::LetGo { end: VrFrameEnd::Superseded, frames: 1 });
    }

    #[test]
    fn a_client_that_reports_nothing_is_judged_at_the_socket_and_missed_rows_at_nothing() {
        let bare = |n| VrFrameRow { received: None, queued: None, decoded: None, displayed: None, end: None, ..row(n) };
        let mut rows: Vec<VrFrameRow> = (1..=10).map(bare).collect();
        rows.retain(|r| r.n != 5);
        let j = judged(&rows, HZ);
        assert_eq!((j.at, j.pictures), (VrSeenAt::Socket, 9));
        assert!(j.late.is_empty(), "a row the reader missed is not a late picture");
        assert!(judged(&rows, 0.0).late.is_empty(), "no refresh, no judgement");
        assert_eq!(judged(&[], HZ).pictures, 0);
    }

    #[test]
    fn a_hop_never_runs_backwards() {
        let r = VrFrameRow { received: Some(21.0), ..row(1) };
        assert_eq!(r.hop_ms(VrHop::Link), Some(0.0));
        assert_eq!(r.hop_ms(VrHop::DecodeWait), Some(6.0));
    }

    #[test]
    fn a_row_and_its_params_survive_the_wire() {
        let r = VrFrameRow { end: Some(VrFrameEnd::TooOld), ..row(3) };
        let v = serde_json::to_value(r).unwrap();
        assert_eq!(v["end"], "too_old");
        assert_eq!(serde_json::from_value::<VrFrameRow>(v).unwrap(), r);
        assert!(serde_json::from_value::<VrStreamFramesParams>(serde_json::json!({"form": 1})).is_err());
        let late = VrLate { n: 1, frame: 2, gap_ms: 40.0, missed: 2, why: VrWhy::Held { hop: VrHop::Encode, ms: 39.0, usual: 9.0 } };
        let v = serde_json::to_value(late).unwrap();
        assert_eq!((&v["why"], &v["hop"]), (&"held".into(), &"encode".into()));
    }
}
