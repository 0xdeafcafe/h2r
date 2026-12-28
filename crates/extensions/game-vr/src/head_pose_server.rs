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
//! `GET /eyes` is the preview's eye stream: the presented frame as
//! Annex-B ([`crate::head_eyes`], docs/extensions/game/vr-head-look.md,
//! "The eye stream"), one long-lived chunked response per connection.
//! `GET /eyes/wire` upgrades the connection to the Quest app's own
//! protocol, `h2-eye-wire/1` ([`crate::eye_wire`], `eye_wire_serve`).
//!
//! `GET /audio` is the game's sound as raw PCM ([`crate::head_audio`],
//! docs/extensions/game/vr-head-look.md, "Sound"), one long-lived
//! response per connection.
//!
//! One accept thread and one reader thread per connection, plain std
//! threads as the agent server takes (`crates/extensions/agent/src/server.rs`);
//! a reader applies a pose straight to the accumulator's atomics, no game
//! thread in between — the view turns at the next present and the tick's
//! overtake lands as any producer's would. Keep-alive holds: a page
//! POSTs its pose every animation frame on one connection.

use std::io::{BufRead, BufReader, Read, Write};
mod eye_feedback;
mod eye_wire_serve;
pub(crate) use eye_wire_serve::wire_now_ns;

use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;
use timeline::host_clock::Instant;

use serde::Deserialize;

/// The page at `GET /`, served verbatim.
const PAGE: &str = include_str!("head_pose_page.html");

/// The shared `/eyes` response headers: chunked, never cached, the
/// connection closed at the end.
const EYES_HEADERS: &str = "HTTP/1.1 200 OK\r\n\
                         transfer-encoding: chunked\r\n\
                         cache-control: no-store\r\n\
                         connection: close\r\n";

/// How long `/eyes` waits on the ring before handing back an empty
/// read: a quiet stream holds the connection open, it does not spin.
const EYES_WAIT: Duration = Duration::from_millis(25);
const EYES_WRITE_TIMEOUT: Duration = Duration::from_secs(1);
const EYES_KEY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the eye wire waits for the encoder's next unit before it
/// asks for a fresh session and key picture: a session that stopped
/// answering (a reconnect's rebuild, a stuck drop) is replaced rather than
/// waited on until the headset gives up on the connection.
const EYES_SILENT: Duration = Duration::from_secs(3);

/// A head pose in the headset's LOCAL space: metres, quaternion
/// `[x, y, z, w]` (OpenXR's order).
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub struct XrPose {
    pub q: [f32; 4],
    pub p: [f32; 3],
}

/// One eye: its pose and its field of view as angles in radians,
/// `[left, right, up, down]` (left and down negative).
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub struct EyePose {
    pub q: [f32; 4],
    pub p: [f32; 3],
    pub fov: [f32; 4],
}

/// The recentre origin: where the head stood and which way it faced
/// when the wearer last clicked the thumbstick. Heading is yaw about
/// LOCAL's up axis, radians.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub struct Origin {
    pub yaw: f32,
    pub p: [f32; 3],
}

/// The latched immersive pose (docs/extensions/game/vr-head-look.md,
/// "Immersive pose"): the newest sample the headset posted, in metres.
/// View only; nothing here writes the player's facing.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub struct ImmersivePose {
    pub head: XrPose,
    pub eyes: [EyePose; 2],
    /// The OpenXR predicted display time, nanoseconds.
    pub time: i64,
    /// Sample id, rising within one epoch.
    pub id: u64,
    /// Recentre count; a higher epoch carries a new origin.
    pub epoch: u32,
    #[serde(default)]
    pub origin: Origin,
    /// The headset's recommended per-eye swapchain extent in pixels; the
    /// eye targets take it (`native_render::immersive::set_sample`).
    #[serde(default)]
    pub extent: [u32; 2],
    /// Both controllers' poses, left first (docs/extensions/game/vr-head-look.md,
    /// "Hands and pad"); absent from a headset with no controllers.
    #[serde(default)]
    pub hands: Option<[input_hands::hands::Hand; 2]>,
    /// The Touch buttons, sticks and triggers.
    #[serde(default)]
    pub pad: Option<input_hands::headset::PadSample>,
}

/// The body of `POST /pose {"mode":"immersive", ...}`.
#[derive(Debug, Deserialize)]
struct ImmersiveBody {
    mode: String,
    #[serde(flatten)]
    pose: ImmersivePose,
    #[serde(default)]
    motion: Vec<MotionEvidence>,
    #[serde(default)]
    cursor: Option<u32>,
    #[serde(default)]
    pointers: [input::pointer::HandSample; 2],
    #[serde(default)]
    press_id: u64,
}

#[derive(Debug, Deserialize)]
struct MotionEvidence {
    id: u64,
    time: i64,
    hands: [input_hands::hands::Hand; 2],
    left_grip: bool,
}

const MOTION_SAMPLES: usize = 8;
const MOTION_WINDOW_NS: i64 = 100_000_000;

impl ImmersivePose {
    /// Whether every number is usable: finite, quaternions non-zero,
    /// each fov left < right and down < up inside a half turn.
    pub fn valid(&self) -> bool {
        let quat = |q: &[f32; 4]| {
            q.iter().all(|v| v.is_finite()) && q.iter().map(|v| v * v).sum::<f32>() > 1e-6
        };
        let fov = |f: &[f32; 4]| {
            f.iter().all(|v| v.is_finite() && v.abs() < std::f32::consts::FRAC_PI_2)
                && f[0] < f[1]
                && f[3] < f[2]
        };
        quat(&self.head.q)
            && self.head.p.iter().all(|v| v.is_finite())
            && self.origin.yaw.is_finite()
            && self.origin.p.iter().all(|v| v.is_finite())
            && self.hands.is_none_or(|h| h.iter().all(input_hands::hands::Hand::valid))
            && self.pad.is_none_or(|p| p.valid())
            && self.eyes.iter().all(|e| {
                quat(&e.q) && e.p.iter().all(|v| v.is_finite()) && fov(&e.fov)
            })
    }
}

/// Parses an immersive POST body. `None` when it is not one (no
/// `"mode":"immersive"`, or fields missing or unusable).
/// A hand with an unusable number (a controller asleep or out of
/// tracking reports zero quaternions) is taken as untracked, `ok` 0 at
/// the identity: the head and pad still land.
pub fn parse_immersive(body: &[u8]) -> Option<ImmersivePose> {
    parse_immersive_body(body).map(|body| body.pose)
}

fn parse_immersive_body(body: &[u8]) -> Option<ImmersiveBody> {
    let mut parsed = serde_json::from_slice::<ImmersiveBody>(body).ok()?;
    if let Some(hands) = parsed.pose.hands.as_mut() {
        for h in hands.iter_mut().filter(|h| !h.valid()) {
            *h = input_hands::hands::Hand::untracked();
        }
    }
    if parsed.motion.len() > MOTION_SAMPLES
        || parsed.pose.hands.is_none()
        || parsed.pose.pad.is_none()
        || !parsed.motion.iter().all(|m| {
            m.id < parsed.pose.id && m.time <= parsed.pose.time
                && parsed.pose.time.saturating_sub(m.time) <= MOTION_WINDOW_NS
                && m.hands.iter().all(input_hands::hands::Hand::valid)
        })
        || !parsed.motion.windows(2).all(|p| p[0].id < p[1].id && p[0].time <= p[1].time)
    {
        parsed.motion.clear();
    }
    (parsed.mode == "immersive" && parsed.pose.valid()).then_some(parsed)
}

struct PoseState {
    held: Option<ImmersivePose>,
    last_taken: Option<timeline::host_clock::Instant>,
    cleared_at: Option<timeline::host_clock::Instant>,
}

static IMMERSIVE: std::sync::Mutex<PoseState> =
    std::sync::Mutex::new(PoseState { held: None, last_taken: None, cleared_at: None });

fn immersive_state() -> std::sync::MutexGuard<'static, PoseState> {
    IMMERSIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Latches `next` over `held`: a lower epoch is a sample from before a
/// recentre and drops; within an epoch only a higher id lands (the
/// connection can deliver a stale one late); a higher epoch always
/// lands, its id starting over. Returns whether it latched.
pub fn latch(held: &mut Option<ImmersivePose>, next: ImmersivePose) -> bool {
    let take = match held {
        None => true,
        Some(cur) => next.epoch > cur.epoch || (next.epoch == cur.epoch && next.id > cur.id),
    };
    if take {
        *held = Some(next);
    }
    take
}

/// The newest latched immersive pose; `None` before the headset has
/// posted one, or after it stopped. Lane 2's read.
pub fn immersive_pose() -> Option<ImmersivePose> {
    immersive_state().held
}

/// Latches one immersive sample into the process-wide slot.
/// How long the held sample counts as the headset's own: a producer
/// silent this long has gone (the app restarted, or another poster),
/// and whatever posts next is taken whatever its epoch and id, or a
/// restarted app's id 0 would lose to the old one's forever.
pub const HELD_FOR: std::time::Duration = input_hands::hands::HELD_FOR;

pub fn apply_immersive(next: ImmersivePose) -> bool {
    apply_immersive_sample(next, &[])
}

fn apply_immersive_sample(next: ImmersivePose, motion: &[MotionEvidence]) -> bool {
    apply_post(next, motion, None)
}

fn apply_post(next: ImmersivePose, motion: &[MotionEvidence], posted: Option<crate::menu_panel::Posted>) -> bool {
    let now = timeline::host_clock::Instant::now();
    #[cfg(feature = "gpu")]
    let projection = crate::xr_projection::project(next.eyes.map(|eye| eye.fov));

    // A newer post or stop may have landed while the projection ran.
    // Order the acceptance, controllers and renderer publication together.
    let mut state = immersive_state();
    if state.cleared_at.is_some_and(|last| now < last) {
        return false;
    }
    if state.last_taken.is_none_or(|last| now - last > HELD_FOR) {
        state.held = None;
    }
    let took = latch(&mut state.held, next);
    if let Some(pad) = next.pad {
        // A stale sample's taps are still real; its held state is not.
        input_hands::headset::Headset::global().push(pad, now, took);
    }
    if took {
        state.last_taken = Some(state.last_taken.map_or(now, |last| last.max(now)));
        // Use the same aspect for ray hits, the panel and the image. The
        // periphery and asymmetric overscan can change the nominal eye shape.
        #[cfg(feature = "gpu")]
        let sample = draw_sample(&next, projection.eyes, projection.generation, projection.degrees, now);
        #[cfg(feature = "gpu")]
        let extent = [sample.extent.0, sample.extent.1];
        #[cfg(not(feature = "gpu"))]
        let extent = next.extent;
        // A menu is a panel in the world: the dominant controller's ray
        // against it is the pointer, the trigger its click
        // (`crate::menu_panel`). The panel is placed from this sample's head
        // when the menu opens and when the epoch turns over.
        input::pointer::global().set_hand_samples(crate::menu_panel::drive(
            crate::menu_panel::screen_now(),
            next.epoch,
            (next.head.p, next.head.q),
            extent,
            next.hands.as_ref(),
            next.pad.map_or([f32::NAN; 2], |p| [p.lt, p.rt]),
            posted,
        ));
        // Hands, head and right stick go to the sim as one admitted sample
        // (`input_hands::hand_admit`); the hands latch below is the renderer's
        // (the gun's drawn prediction) and the agent's read, nothing aims
        // from it.
        let lift = rig_lift(&next.origin, next.head.p);
        let head = lifted(unorigin(&next.origin, next.head.q, next.head.p), lift);
        let hands = next.hands.map(|h| lift_hands(recentred_hands(&next.origin, h), lift));
        if let Some(hands) = hands {
            input_hands::hands::set_at(hands, now);
        }
        let current = input_hands::hand_admit::Sample {
            epoch: next.epoch, id: next.id, head: Some(head), hands,
            left_grip: next.pad.is_some_and(|p| (p.b | p.edge) & input_hands::headset::bit::LEFT_GRIP != 0),
            right_grip: next.pad.is_some_and(|p| (p.b | p.edge) & input_hands::headset::bit::RIGHT_GRIP != 0),
            rx: next.pad.map(|p| p.rx),
        };
        if motion.is_empty() {
            input_hands::hand_admit::submit(0, current);
        } else {
            let mut batch = [current; MOTION_SAMPLES + 1];
            for (slot, m) in batch.iter_mut().zip(motion) {
                *slot = input_hands::hand_admit::Sample {
                    epoch: next.epoch,
                    id: m.id,
                    head: None,
                    hands: Some(lift_hands(recentred_hands(&next.origin, m.hands), lift)),
                    left_grip: m.left_grip,
                    right_grip: false,
                    rx: None,
                };
            }
            input_hands::hand_admit::submit_batch(0, &batch[..=motion.len()]);
        }
        #[cfg(feature = "gpu")]
        {
            projection.accept();
            native_render::immersive::set_sample(Some(sample));
            drive_look(&sample.draw_pose);
        }
    }
    took
}

#[cfg(feature = "gpu")]
fn draw_sample(
    next: &ImmersivePose,
    fovs: ::xr_projection::EyeFovs,
    generation: u32,
    overscan_degrees: f32,
    received_at: timeline::host_clock::Instant,
) -> native_render_pose::Sample {
    let [w, h] = eye_extent(overscan_extent(next.extent, next.eyes[0].fov));
    let stream = vr_tuning::get().stream;
    // Each eye is drawn larger than it is encoded and squeezed into the
    // stream's eye (foveated encoding, `gfx::foveation`), or (inset
    // foveation, the default) drawn twice: a periphery and a centre inset.
    let (extent, encoded, inset) = match inset_plan(next, &fovs, &stream) {
        Some((plan, inset)) => {
            let [rw, rh] = plan.periphery_drawn;
            let [ew, eh] = plan.periphery_encoded;
            ((rw, rh), (ew, eh), Some(inset))
        }
        None => {
            let [rw, rh] = gfx::foveation::render_extent_at([w, h], stream.render_scale);
            ((rw, rh), (w, h), None)
        }
    };
    let mut draw_pose = local_pose(next, fovs);
    let lift = rig_lift(&next.origin, next.head.p);
    draw_pose.head = lifted(unorigin(&next.origin, next.head.q, next.head.p), lift);
    for (q, p, _) in &mut draw_pose.eyes {
        (*q, *p) = lifted(unorigin(&next.origin, *q, *p), lift);
    }
    native_render_pose::Sample {
        draw_pose,
        local_pose: local_pose(next, fovs),
        extent,
        encoded,
        generation,
        overscan_degrees,
        received_at,
        inset,
    }
}

/// Inset foveation's sizes and windows for `next` (`stream.foveation:
/// inset`; docs/extensions/game/vr-head-look.md, "Inset foveation"): each
/// eye's inset is `stream.inset_deg` about its forward axis, cut to the
/// headset's own field; the periphery is the drawn field `fovs` (the
/// headset's widened by the margin). The densities are the tuning's at
/// the default VR Resolution, scaled by the row in force; `stream.eye_cap`
/// and `stream.render_scale` do not apply. `None` in warp mode or for a
/// pose with no extent.
#[cfg(feature = "gpu")]
fn inset_plan(
    next: &ImmersivePose,
    fovs: &::xr_projection::EyeFovs,
    stream: &vr_tuning::Stream,
) -> Option<(gfx::foveation::InsetPlan, native_render_pose::InsetViews)> {
    if stream.foveation != vr_tuning::Foveation::Inset || next.extent.contains(&0) {
        return None;
    }
    let row = ::frame_types::vr_resolution::get() as f32 / ::frame_types::vr_resolution::DEFAULT as f32;
    let windows: [[f32; 4]; 2] = std::array::from_fn(|i| gfx::foveation::inset_fov(next.eyes[i].fov, stream.inset_deg));
    let plan = gfx::foveation::InsetPlan::new(fovs[0], windows[0], stream.inset_ppd * row, stream.periphery_ppd * row, stream.periphery_scale);
    let views = native_render_pose::InsetViews { fovs: windows, extent: (plan.inset[0], plan.inset[1]) };
    Some((plan, views))
}

#[cfg(feature = "gpu")]
fn local_pose(pose: &ImmersivePose, fovs: ::xr_projection::EyeFovs) -> native_render_pose::ImmersivePose {
    native_render_pose::ImmersivePose {
        epoch: pose.epoch,
        id: pose.id,
        time: pose.time,
        head: (pose.head.q, pose.head.p),
        eyes: std::array::from_fn(|i| (pose.eyes[i].q, pose.eyes[i].p, fovs[i])),
    }
}

/// The largest eye the stream carries, width by height, at a VR
/// Resolution of `percent` (`frame_types::vr_resolution`): the VR tuning's
/// `stream.eye_cap` (2064x2304 by default, 2580x2880 at 125) scaled, both
/// sides even. Two eyes side by side must stay inside the headset
/// decoder's frame (`codec.c`'s `MAX_W` x `MAX_H`, 8192x4608, which the
/// tuning's bounds and the row's 125 keep it under, as they do HEVC
/// level 6.2's 35.65 million luma samples) and the 8192x8192 its
/// `c2.qti.hevc.decoder` takes (docs/extensions/game/vr-head-look.md,
/// "Resolution").
pub fn eye_cap(percent: u32) -> [u32; 2] {
    ::frame_types::vr_resolution::scaled(::vr_tuning::get().stream.eye_cap, percent)
}

/// The headset's per-eye extent, scaled by the VR Resolution row and then
/// down to fit its cap ([`eye_cap`]), aspect kept and both sides even; zero
/// stays zero (not sent).
pub fn eye_extent(extent: [u32; 2]) -> [u32; 2] {
    fit_extent(extent, ::frame_types::vr_resolution::get())
}

/// [`eye_extent`] at `percent`.
pub fn fit_extent(extent: [u32; 2], percent: u32) -> [u32; 2] {
    let cap = eye_cap(percent);
    let [w, h] = ::frame_types::vr_resolution::scaled(extent, percent);
    if w <= cap[0] && h <= cap[1] {
        return [w, h];
    }
    // The tighter of the two ratios, so both sides fit.
    let (num, den) = if u64::from(cap[0]) * u64::from(h) <= u64::from(cap[1]) * u64::from(w) {
        (u64::from(cap[0]), u64::from(w))
    } else {
        (u64::from(cap[1]), u64::from(h))
    };
    // Even sides: the encoder's 4:2:0 chroma halves them.
    let fit = |v: u32| ((u64::from(v) * num / den) as u32) & !1;
    [fit(w), fit(h)]
}

/// The stock overscan projection, the VR tuning's `stream.overscan_deg`
/// (20 by default; inset foveation, the default, keeps the centre sharp at that margin). The picture is
/// shown 100 to 150 ms after the pose it was drawn from; a head turning at
/// 80 to 100 degrees a second (a look around, not a flick) moves 8 to 15
/// degrees in that time, and the margin covers it, so the picture's edge
/// stays outside the view. The margin costs resolution: the frame is
/// capped ([`eye_cap`]), so every degree of margin is pixels taken from
/// the centre. Each eye is drawn, and its render record
/// carries, the headset's fov widened by this much on every side.
/// The stock projection also sets the target extent during live tuning.
pub fn overscan_fov(fov: [f32; 4]) -> [f32; 4] {
    ::xr_projection::widen(fov, ::vr_tuning::get().stream.overscan_deg)
}

/// The eye extent for the widened fov: the headset's `extent` grown by the
/// ratio of the widened fov's tangent span to its own, per axis, so a
/// pixel keeps the angular size the headset has at its centre (pixels are
/// uniform in the tangent). The stream cap ([`eye_extent`]) then scales it
/// down if it must. Zero stays zero.
pub fn overscan_extent([w, h]: [u32; 2], fov: [f32; 4]) -> [u32; 2] {
    let span = |a: f32, b: f32| b.tan() - a.tan();
    let wide = overscan_fov(fov);
    let grow = |v: u32, a: (f32, f32), b: (f32, f32)| {
        (v as f32 * span(b.0, b.1) / span(a.0, a.1)).round() as u32
    };
    [
        grow(w, (fov[0], fov[1]), (wide[0], wide[1])),
        grow(h, (fov[3], fov[2]), (wide[3], wide[2])),
    ]
}


/// The eye separation a bench sample derives its eyes with, metres
/// (`bench.ipd_m` of `vr_tuning`).
pub fn bench_ipd() -> f32 {
    vr_tuning::get().bench.ipd_m
}
/// The field of view a bench sample's eyes take: `[left, right, up, down]`
/// radians, a Quest 3's order of size (a guess, not measured; `bench.fov`).
pub fn bench_fov() -> [f32; 4] {
    vr_tuning::get().bench.fov
}
/// The per-eye pixels a bench sample asks for: half a Quest 3 eye.
pub const BENCH_EXTENT: [u32; 2] = [1032, 1104];

/// A sample an agent posts instead of a headset (`vr.pose.set`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BenchSample {
    pub head: XrPose,
    /// Both eyes; `None` derives them from `head`, `ipd` and `fov`.
    pub eyes: Option<[EyePose; 2]>,
    pub ipd: Option<f32>,
    pub fov: Option<[f32; 4]>,
    pub extent: Option<[u32; 2]>,
    pub hands: Option<[input_hands::hands::Hand; 2]>,
    pub pad: Option<input_hands::headset::PadSample>,
}

/// `v` rotated by the quaternion `q` (`[x, y, z, w]`, normalised first).
fn rotate_by(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let n = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    let [x, y, z, w] = if n > 1e-6 { q.map(|c| c / n) } else { [0.0, 0.0, 0.0, 1.0] };
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// The sample as the headset would post it: eyes derived from the head
/// (each `ipd / 2` off it along its right, the head's orientation, the
/// fov) unless given, zero recentre origin, the epoch and id given.
pub fn bench_sample(s: BenchSample, epoch: u32, id: u64) -> ImmersivePose {
    let eyes = s.eyes.unwrap_or_else(|| {
        let half = s.ipd.unwrap_or_else(bench_ipd) * 0.5;
        let right = rotate_by(s.head.q, [1.0, 0.0, 0.0]);
        let eye = |side: f32| EyePose {
            q: s.head.q,
            p: [0, 1, 2].map(|i| s.head.p[i] + side * half * right[i]),
            fov: s.fov.unwrap_or_else(bench_fov),
        };
        [eye(-1.0), eye(1.0)]
    });
    ImmersivePose {
        head: s.head,
        eyes,
        time: 0,
        id,
        epoch,
        origin: Origin::default(),
        extent: s.extent.unwrap_or(BENCH_EXTENT),
        hands: s.hands,
        pad: s.pad,
    }
}

static BENCH_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Posts a bench sample through [`apply_immersive`]: its epoch one above
/// the held sample's, its id rising, so it lands over whatever is held.
/// Returns the pose posted and whether it was taken.
pub fn post_bench(s: BenchSample) -> (ImmersivePose, bool) {
    let epoch = immersive_pose().map_or(1, |p| p.epoch.saturating_add(1));
    let id = BENCH_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let pose = bench_sample(s, epoch, id);
    let took = apply_immersive(pose);
    (pose, took)
}

/// Forgets the latched immersive pose.
pub fn clear_immersive() {
    let mut state = immersive_state();
    state.held = None;
    // A projection that began before this clear must not republish.
    state.last_taken = None;
    state.cleared_at = Some(timeline::host_clock::Instant::now());
    input_hands::hands::clear();
    input::pointer::global().set_hand_samples(Default::default());
    crate::menu_panel::reset();
    input_hands::hand_admit::clear();
    input_hands::headset::Headset::global().clear();
    #[cfg(feature = "gpu")]
    {
        native_render::immersive::set_sample(None);
        release_look();
    }
}

/// The head yaw beyond which a chase camera starts to swing, radians
/// (`chase_look.deadzone_deg` of `vr_tuning`).
pub fn chase_look_deadzone() -> f32 {
    vr_tuning::get().chase_look.deadzone_deg * std::f32::consts::PI / 180.0
}
/// The chase camera's swing per radian of head yaw past the deadzone (`chase_look.k`).
pub fn chase_look_k() -> f32 {
    vr_tuning::get().chase_look.k
}

/// The look offset for a recentred head `yaw` (+ left) in a chase camera:
/// `K * (yaw - dead)` with the yaw's sign past the deadzone, none inside.
/// An offset, not a rate: the head back at centre returns the camera.
pub fn chase_look(yaw: f32) -> Option<f32> {
    let past = yaw.abs() - chase_look_deadzone();
    (yaw.is_finite() && past > 0.0).then(|| yaw.signum() * chase_look_k() * past)
}

/// The chase swing the head asks for (radians, + turns left), as f32
/// bits; the tick turns the aim by its change ([`chase_swing_step`]).
static SWING_WANTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The swing the aim has taken so far.
static SWING_APPLIED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The swing the head asks for now.
pub fn chase_swing() -> f32 {
    f32::from_bits(SWING_WANTED.load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(feature = "gpu")]
fn set_swing(yaw: f32) {
    SWING_WANTED.store(yaw.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// One tick's share of the swing: the change since the last tick, which
/// the tick turns the aim by (+ left), and records as taken. An offset,
/// not a rate: the head back inside the deadzone asks for 0 and the aim
/// turns back by what it took.
pub fn chase_swing_step() -> f32 {
    use std::sync::atomic::Ordering::Relaxed;
    let want = chase_swing();
    let had = f32::from_bits(SWING_APPLIED.swap(want.to_bits(), Relaxed));
    want - had
}

#[cfg(feature = "gpu")]
/// The recentred head's yaw about +Y, + turning left: the heading of its
/// forward (-Z) as `atan2(-x, -z)`.
fn head_yaw(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    let n = (x * x + y * y + z * z + w * w).sqrt();
    if n <= 1e-6 {
        return 0.0;
    }
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
    // The rotated forward (0, 0, -1): x = -2(xz + wy), z = -(1 - 2(x^2 + y^2)).
    let fx = -2.0 * (x * z + w * y);
    let fz = -(1.0 - 2.0 * (x * x + y * y));
    (-fx).atan2(-fz)
}

#[cfg(feature = "gpu")]
/// Asks for the chase swing for `pose`'s head ([`chase_look`]); none when
/// the view is not a chase camera or the head is inside the deadzone.
fn drive_look(pose: &native_render_pose::ImmersivePose) {
    let look = native_render::immersive::chase().then(|| chase_look(head_yaw(pose.head.0))).flatten();
    set_swing(look.unwrap_or(0.0));
}

#[cfg(feature = "gpu")]
/// The swing ends with the pose: the aim turns back by what it took.
fn release_look() {
    set_swing(0.0);
}

/// The quaternion `[x, y, z, w]` turning `a` radians about +Y.
fn yaw_quat(a: f32) -> [f32; 4] {
    [0.0, (a * 0.5).sin(), 0.0, (a * 0.5).cos()]
}

/// `a * b` for `[x, y, z, w]` quaternions.
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// One LOCAL-space pose in the recentred frame: the recentre origin's
/// position taken off, then its yaw undone, so straight ahead at the
/// recentre is the camera's forward and the head there is the eye point.
fn unorigin(o: &Origin, q: [f32; 4], p: [f32; 3]) -> ([f32; 4], [f32; 3]) {
    let (s, c) = (-o.yaw).sin_cos();
    let d = [p[0] - o.p[0], p[1] - o.p[1], p[2] - o.p[2]];
    let p = [d[0] * c + d[2] * s, d[1], -d[0] * s + d[2] * c];
    (quat_mul(yaw_quat(-o.yaw), q), p)
}

/// What to add to a recentred height `y` (metres over the camera) so the
/// eye stays within `limits`: no lower than `below_m` under the camera (a
/// crouched unit's eye height) and no higher than `above_m` over it, after the
/// `lift_m` the player asked for.
pub fn eye_lift_for(y: f32, limits: &vr_tuning::EyeHeight) -> f32 {
    if !y.is_finite() {
        return 0.0;
    }
    (y + limits.lift_m).clamp(-limits.below_m, limits.above_m) - y
}

/// The lift ([`eye_lift_for`], the tuning's `eye_height`) for a head at
/// `head_p` under the recentre origin `o`: the whole rig, head, eyes and
/// hands, moves by it, so what the hands do against the head is unchanged.
fn rig_lift(o: &Origin, head_p: [f32; 3]) -> f32 {
    eye_lift_for(head_p[1] - o.p[1], &vr_tuning::get().eye_height)
}

fn lifted((q, mut p): ([f32; 4], [f32; 3]), lift: f32) -> ([f32; 4], [f32; 3]) {
    p[1] += lift;
    (q, p)
}

fn lift_hands(mut hands: [input_hands::hands::Hand; 2], lift: f32) -> [input_hands::hands::Hand; 2] {
    for h in &mut hands {
        h.grip.p[1] += lift;
        h.aim.p[1] += lift;
    }
    hands
}

/// Both hands in the recentred frame: positions and orientations through
/// [`unorigin`], and the velocities turned by the same yaw (they are
/// directions, so the origin's position does not move them).
pub fn recentred_hands(o: &Origin, hands: [input_hands::hands::Hand; 2]) -> [input_hands::hands::Hand; 2] {
    let (s, c) = (-o.yaw).sin_cos();
    let dir = |v: [f32; 3]| [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c];
    hands.map(|h| {
        let pose = |p: input_hands::hands::Pose| {
            let (q, p) = unorigin(o, p.q, p.p);
            input_hands::hands::Pose { q, p }
        };
        input_hands::hands::Hand { grip: pose(h.grip), aim: pose(h.aim), v: dir(h.v), w: dir(h.w), ok: h.ok }
    })
}

#[cfg(feature = "gpu")]
use native_render::immersive as native_render_pose;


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

/// Whether a POST body names the immersive form.
fn is_immersive(body: &[u8]) -> bool {
    body.windows(11).any(|w| w == b"\"immersive\"")
}

/// Applies one POST's action to the accumulator.
pub fn apply(action: PoseAction) {
    match action {
        PoseAction::Pose(yaw, pitch) => input::head_look::set(0, yaw, pitch),
        PoseAction::Turn(yaw, pitch) => input::head_look::add(yaw, pitch),
        PoseAction::Recenter => input::head_look::recenter(),
        PoseAction::Stop => {
            input::head_look::clear();
            clear_immersive();
        }
    }
}

/// One HTTP request off a connection: the method, the path and the body.
#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
    cursor_art: bool,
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
    let mut cursor_art = false;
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
        } else if let Some(value) = lower.strip_prefix("x-h2-cursor-art:") {
            cursor_art = value.trim() == "1";
        }
    }
    if length > 16 * 1024 { return None; }
    let mut body = vec![0; length];
    if length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(Request { method, path, body, cursor_art })
}

/// One cache per pose socket. A reconnect always picks up the whole pair,
/// even if another headset has already seen this package.
#[derive(Default)]
struct CursorDelivery {
    sent: Option<(u64, bool)>,
}

impl CursorDelivery {
    fn update(
        &mut self,
        revision: u64,
        covenant: bool,
        load: impl FnOnce(bool) -> Option<crate::pointer_cursor::HeadsetCursor>,
    ) -> Option<(String, Vec<u8>)> {
        let key = (revision, covenant);
        if self.sent == Some(key) {
            return None;
        }
        self.sent = Some(key);
        let Some(mut art) = load(covenant) else {
            return Some(("x-h2-cursor-art: 0,0,0,0,0\r\n".into(), Vec::new()));
        };
        let [r, g, b] = art.colour;
        // A 128 by 128 RGBA image is 64 KiB before PNG framing.
        let valid = 1..=96 * 1024;
        if art.picture && valid.contains(&art.rest.len()) && valid.contains(&art.pressed.len()) {
            let split = art.rest.len();
            art.rest.append(&mut art.pressed);
            Some((format!("x-h2-cursor-art: 2,{r},{g},{b},{split}\r\n"), art.rest))
        } else {
            if art.picture {
                eprintln!("head pose: cursor picture missing or too large, using a dot");
            }
            Some((format!("x-h2-cursor-art: 1,{r},{g},{b},0\r\n"), Vec::new()))
        }
    }
}

/// The `x-h2-rumble` answer header line: the game's left and right motors
/// as `<left u16>,<right u16>`; the headset plays them as haptics. Always
/// sent on an immersive answer, so the headset learns when they stop.
pub fn rumble_header(r: input::gamepad::Rumble) -> String {
    format!("x-h2-rumble: {},{}\r\n", r.left_motor, r.right_motor)
}

/// Serves one connection: the page, the pose POSTs, and `/eyes`'s
/// stream, until it closes.
/// Connections that have posted an immersive pose and are still open.
static POSTERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A pose-posting connection's end: the last one to end releases the
/// headset's pose, hands and pad. An `adb reverse` socket closes with the
/// cable, so a pulled cable stops the input at once instead of a second
/// later; a headset reconnecting posts on its new connection before the
/// old one is dropped, so a reconnect releases nothing.
struct PosterGuard(bool);

impl PosterGuard {
    fn posted(&mut self) {
        if !self.0 {
            self.0 = true;
            POSTERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl Drop for PosterGuard {
    fn drop(&mut self) {
        if self.0 && POSTERS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            // Release first: saving the ring writes a file and lists the
            // recordings directory (decoding each file), which can take
            // seconds, and a pulled headset's input must not wait on it.
            clear_immersive();
            crate::vr_record::save_session();
        }
    }
}

/// One `/app` answer: the state after the op, as JSON.
fn app_answer(op: crate::app_control::Op, why: Option<&str>) -> (&'static str, &'static str, Vec<u8>) {
    let status = crate::app_control::handle(op, why);
    (
        "HTTP/1.1 200 OK",
        "application/json",
        serde_json::to_vec(&status).unwrap_or_default(),
    )
}

fn serve(mut stream: TcpStream) {
    // No Nagle: a pose answer is two small writes (head, body), and the
    // chunks of the eye stream are written one a unit; held back for an
    // ACK that a delayed-ACK peer sends 40 ms late, each is a frame of
    // delay.
    let _ = stream.set_nodelay(true);
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let opened_in = generation();
    let mut poster = PosterGuard(false);
    let mut cursor = CursorDelivery::default();
    while let Some(request) = read_request(&mut reader) {
        // A closed service answers nothing and applies nothing.
        if generation() != opened_in {
            return;
        }
        // The eye stream holds the connection for as long as the
        // client stays: it answers outside the request loop, which
        // ends with the connection (`connection: close`).
        // `/eyes/wire` is the Quest app's stream: the connection switches
        // to `h2-eye-wire/1` and the request's reader goes with it.
        // `/eyes?profile=immersive` is the headset's encode (full frame,
        // hardware HEVC, a render record SEI per access unit) as plain
        // chunks, for `questsim`; bare `/eyes` is the page's preview stream.
        let (route, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        if request.method == "GET" && route == crate::eye_wire::PATH {
            eye_wire_serve::serve(&mut stream, reader);
            return;
        }
        if request.method == "GET" && route == "/eyes" {
            let immersive = query.split('&').any(|q| q == "profile=immersive");
            if immersive {
                // `ten=0`: the client's decoder could not run Main10.
                crate::head_eyes::set_client_eight_bit(query.split('&').any(|q| q == "ten=0"));
            }
            serve_eyes(&mut stream, immersive);
            return;
        }
        if request.method == "GET" && route == "/audio" {
            crate::head_audio::serve(&mut stream);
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
            ("POST", "/pose") if is_immersive(&request.body) => {
                match parse_immersive_body(&request.body) {
                    Some(body) => {
                        poster.posted();
                        crate::vr_record::record(&body.pose);
                        let posted = body.cursor.map(|generation| crate::menu_panel::Posted {
                            generation, pointers: body.pointers, press_id: body.press_id,
                        });
                        apply_post(body.pose, &body.motion, posted);
                        ("HTTP/1.1 204 No Content", "text/plain", Vec::new())
                    }
                    None => (
                        "HTTP/1.1 400 Bad Request",
                        "text/plain",
                        b"{mode:\"immersive\", head, eyes[2], time, id, epoch, hands?[2], pad?}".to_vec(),
                    ),
                }
            }
            ("POST", "/pose") => {
                match serde_json::from_slice::<PoseParams>(&request.body) {
                    Ok(params) if params.action().is_some() => {
                        if let Some(action) = params.action() {
                            apply(action);
                        }
                        ("HTTP/1.1 204 No Content", "text/plain", Vec::new())
                    }
                    _ => (
                        "HTTP/1.1 400 Bad Request",
                        "text/plain",
                        b"{yaw, pitch} | {dyaw, dpitch} | {recenter: true} | {stop: true}"
                            .to_vec(),
                    ),
                }
            }
            // The Quest app's own controls: pause, quality, back to flat
            // (`app_control`). GET reads the state.
            ("GET", "/app") => app_answer(crate::app_control::Op::Status, None),
            ("POST", "/app") => match crate::app_control::parse(&request.body) {
                Ok((op, why)) => app_answer(op, why.as_deref()),
                Err(why) => ("HTTP/1.1 400 Bad Request", "text/plain", why.into_bytes()),
            },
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
        let (mut status, mut kind, mut body) = answer;
        let rumble = if request.method == "POST" && request.path == "/pose" && is_immersive(&request.body) {
            // The menu panel's placement rides the same answer
            // (`x-h2-panel`, absent unless a menu is up or a cutscene plays now).
            let (panel, species) = crate::menu_panel::header_and_species();
            let mut headers = rumble_header(input_hands::headset::Headset::global().rumble()) + &panel;
            if request.cursor_art && status == "HTTP/1.1 204 No Content"
                && let Some(covenant) = species
                && let Some((header, pngs)) = cursor.update(
                    crate::pointer_cursor::revision(), covenant, crate::pointer_cursor::headset,
                )
            {
                headers.push_str(&header);
                if !pngs.is_empty() {
                    status = "HTTP/1.1 200 OK";
                    kind = "application/octet-stream";
                    body = pngs;
                }
            }
            headers
        } else {
            String::new()
        };
        let head = format!(
            "{status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-store\r\n{rumble}connection: keep-alive\r\n\r\n",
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
static EYES_READER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn eyes_end(ticket: u64, opened_in: u64) -> Option<&'static str> {
    if generation() != opened_in {
        Some("the headset service closed")
    } else if EYES_TICKET.load(std::sync::atomic::Ordering::SeqCst) != ticket {
        Some("a newer client took the stream")
    } else if !crate::head_eyes::available() {
        Some("the encoder gave up")
    } else {
        None
    }
}

fn serve_eyes(stream: &mut TcpStream, immersive: bool) {
    use crate::head_eyes::{self, Profile};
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
    let opened_in = generation();
    let _open = crate::head_pose_adb::EyesGuard::new();
    let _reader = EYES_READER.lock().unwrap_or_else(|e| e.into_inner());
    if eyes_end(ticket, opened_in).is_some() {
        return;
    }
    let _ = stream.set_write_timeout(Some(EYES_WRITE_TIMEOUT));
    head_eyes::set_profile(if immersive { Profile::Immersive } else { Profile::Preview });
    if immersive {
        head_eyes::restore_immersive_rate();
    }
    let codec = if immersive { "hevc" } else { "h264" };
    let headers = format!("{EYES_HEADERS}content-type: video/{codec}\r\n\r\n");
    if stream.write_all(headers.as_bytes()).is_err() {
        return;
    }
    head_eyes::attach();
    crate::stream_perf::route(stream.peer_addr().ok().map(|a| a.ip()));
    let ended = send_eyes(stream, ticket, opened_in);
    crate::stream_perf::route(None);
    eprintln!("head pose: /eyes ended: {ended}");
    let _ = stream.write_all(chunk_end());
    let _ = stream.flush();
    head_eyes::detach();
}

fn send_eyes(stream: &mut TcpStream, ticket: u64, opened_in: u64) -> &'static str {
    use crate::head_eyes;
    // The pinned key access unit first, so a client joining between key
    // frames decodes from its first chunk instead of waiting the
    // interval out.
    if let Some(key) = head_eyes::last_key()
        && stream.write_all(&chunk(&key.elementary())).is_err()
    {
        return "the client's socket failed";
    }
    loop {
        if let Some(reason) = eyes_end(ticket, opened_in) {
            return reason;
        }
        if let Some(entry) = head_eyes::take_next(EYES_WAIT) {
            let began = Instant::now();
            if stream.write_all(&chunk(&entry.elementary())).is_err() {
                return "the client's socket failed";
            }
            crate::stream_perf::write_took(began.elapsed());
            head_eyes::sent(&entry);
        }
    }
}

/// The wait for a stream's first key picture is overdue only when the
/// encoder has had its time and no key is still to be made: while the
/// next frame will be the key, the stream waits for it.
fn key_wait_over(no_unit_sent: bool, now: Instant, deadline: Instant, key_pending: bool) -> bool {
    no_unit_sent && now >= deadline && !key_pending
}

/// One RFC 2616 chunk: the payload framed as
/// `<hex length>\r\n<payload>\r\n`, ready to write. `pub(crate)` for
/// `head_eyes`'s framing test.
pub fn chunk(bytes: &[u8]) -> Vec<u8> {
    let header = format!("{:x}\r\n", bytes.len());
    let mut framed = Vec::with_capacity(header.len() + bytes.len() + 2);
    framed.extend_from_slice(header.as_bytes());
    framed.extend_from_slice(bytes);
    framed.extend_from_slice(b"\r\n");
    framed
}

/// The zero chunk that ends a chunked stream.
pub fn chunk_end() -> &'static [u8] {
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
    match open(port, lan, "H2_HEAD_POSE") {
        Ok(()) => crate::head_pose_adb::offer(port),
        Err(why) => eprintln!("head pose: {why}"),
    }
}

/// The listener the headset service holds: who opened it, where, and the
/// flag that ends its accept thread.
struct Running {
    port: u16,
    lan: bool,
    opened_by: &'static str,
    since: timeline::host_clock::Instant,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

static SERVICE: std::sync::Mutex<Option<Running>> = std::sync::Mutex::new(None);

/// Bumped by [`close`]: a connection opened before it ends at its next
/// request or chunk, so a closed service keeps no stream and applies no pose.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn service_state() -> std::sync::MutexGuard<'static, Option<Running>> {
    SERVICE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// What the service holds, for `vr.stream.status`: port, interfaces, who
/// opened it and for how long. `None` while closed.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceInfo {
    pub port: u16,
    pub lan: bool,
    pub opened_by: &'static str,
    pub since: Duration,
}

pub fn service() -> Option<ServiceInfo> {
    service_state().as_ref().map(|r| ServiceInfo {
        port: r.port,
        lan: r.lan,
        opened_by: r.opened_by,
        since: r.since.elapsed(),
    })
}

/// Opens the service on `port` (every interface with `lan`): one accept
/// thread that [`close`] ends and releases the port of, one reader thread
/// per connection. Open already on the same port and interfaces is
/// success; on another is a named refusal, and a port another process
/// holds is a named failure.
pub fn open(port: u16, lan: bool, opened_by: &'static str) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut state = service_state();
    if let Some(held) = state.as_ref() {
        return if (held.port, held.lan) == (port, lan) {
            Ok(())
        } else {
            Err(format!(
                "the headset service is already open on port {} ({}); close it first",
                held.port,
                if held.lan { "every interface" } else { "loopback" }
            ))
        };
    }
    let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    // A service just closed frees its port within one accept poll.
    let mut bound = TcpListener::bind((host, port));
    for _ in 0..10 {
        if bound.as_ref().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(30));
        bound = TcpListener::bind((host, port));
    }
    let listener =
        bound.map_err(|why| format!("not listening on {host}:{port}: {why} (is the port in use?)"))?;
    listener
        .set_nonblocking(true)
        .map_err(|why| format!("the listener on {host}:{port} cannot poll: {why}"))?;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&stop);
    thread::Builder::new()
        .name("head-pose-accept".to_owned())
        .spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        _ = stream.set_nonblocking(false);
                        _ = thread::Builder::new()
                            .name("head-pose-serve".to_owned())
                            .spawn(move || {
                                // The eye stream's socket writes: the game's own priority.
                                background::raise_current();
                                serve(stream)
                            });
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
            // The listener drops here: the port is free again.
        })
        .map_err(|why| format!("no accept thread: {why}"))?;
    eprintln!(
        "head pose: listening on http://{host}:{port}/ (adb reverse tcp:{port} tcp:{port})"
    );
    *state = Some(Running { port, lan, opened_by, since: timeline::host_clock::Instant::now(), stop });
    Ok(())
}

/// Closes the service: the accept thread ends and frees the port, every
/// open connection ends at its next request or chunk, and the headset's
/// pose, hands and pad are released ([`clear_immersive`]). False when it
/// was not open (the release still happens).
pub fn close() -> bool {
    let held = service_state().take();
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(held) = &held {
        held.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        eprintln!("head pose: closed (port {})", held.port);
    }
    crate::head_audio::end_streams();
    clear_immersive();
    held.is_some()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn cursor_art_follows_the_package_and_profile_once_per_connection() {
        let pair = |covenant: bool| Some(crate::pointer_cursor::HeadsetCursor {
            picture: true,
            colour: [12, 34, 255],
            rest: vec![1, 0, u8::from(covenant)],
            pressed: vec![3, 4],
        });
        let mut socket = CursorDelivery::default();
        let first = socket.update(4, false, pair).unwrap();
        assert_eq!(first.0, "x-h2-cursor-art: 2,12,34,255,3\r\n");
        assert_eq!(first.1, [1, 0, 0, 3, 4]);
        assert!(socket.update(4, false, |_| panic!("already sent")).is_none());
        assert_eq!(socket.update(4, true, pair).unwrap().1, [1, 0, 1, 3, 4]);
        assert_eq!(CursorDelivery::default().update(4, false, pair).unwrap(), first);
        let dot = socket.update(5, true, |covenant| {
            let mut art = pair(covenant)?;
            art.picture = false;
            Some(art)
        }).unwrap();
        assert_eq!(dot, ("x-h2-cursor-art: 1,12,34,255,0\r\n".into(), vec![]));
        let oversized = socket.update(6, true, |covenant| {
            let mut art = pair(covenant)?;
            art.pressed.resize(96 * 1024 + 1, 0);
            Some(art)
        }).unwrap();
        assert_eq!(oversized, dot);
        let stock = socket.update(7, true, |_| None).unwrap();
        assert_eq!(stock, ("x-h2-cursor-art: 0,0,0,0,0\r\n".into(), vec![]));
    }

    #[test]
    fn the_key_wait_does_not_end_while_the_next_frame_is_the_key() {
        let now = Instant::now();
        let past = now - Duration::from_secs(1);
        assert!(key_wait_over(true, now, past, false), "overdue, no key coming");
        assert!(!key_wait_over(true, now, past, true), "a key is still to be made");
        assert!(!key_wait_over(true, now, now + Duration::from_secs(1), false), "not yet due");
        assert!(!key_wait_over(false, now, past, false), "a unit was sent");
    }

    /// The tests share the process-wide latch; one at a time.
    pub static IMMERSIVE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn sample(id: u64, epoch: u32) -> ImmersivePose {
        let eye = EyePose {
            q: [0.0, 0.0, 0.0, 1.0],
            p: [0.03, 1.6, 0.0],
            fov: [-0.8, 0.7, 0.75, -0.8],
        };
        ImmersivePose {
            head: XrPose { q: [0.0, 0.0, 0.0, 1.0], p: [0.0, 1.6, 0.0] },
            eyes: [eye, eye],
            time: 1000 + id as i64,
            id,
            epoch,
            origin: Origin::default(),
            extent: [0, 0],
            hands: None,
            pad: None,
        }
    }

    const HANDS: &str = r#","hands":[
        {"grip":{"q":[0,0,0,1],"p":[-0.2,1.2,-0.3]},"aim":{"q":[0,0,0,1],"p":[-0.2,1.2,-0.4]},"v":[0,0,-1],"w":[0,0,0],"ok":3},
        {"grip":{"q":[0,0,0,1],"p":[0.2,1.2,-0.3]},"aim":{"q":[0,0,0,1],"p":[0.2,1.2,-0.4]},"v":[0,0,0],"w":[0,0,0],"ok":3}],
        "pad":{"b":1,"edge":2,"lx":0.5,"ly":-0.5,"rx":0,"ry":1,"lt":0,"rt":1,"lg":0.1,"rg":0.9}}"#;

    fn body_with_hands() -> String {
        let mut b = BODY.trim_end().strip_suffix('}').expect("an object").to_owned();
        b.push_str(HANDS);
        b
    }

    #[test]
    fn quest_posts_both_the_held_point_and_the_original_press_id() {
        let mut body: serde_json::Value = serde_json::from_str(&body_with_hands()).unwrap();
        assert_eq!(parse_motion_test(&body).unwrap().cursor, None);
        body["cursor"] = 17.into();
        body["press_id"] = 6.into();
        body["pointers"] = serde_json::json!([
            {"pos":null,"down":false,"pressed":false},
            {"pos":[0.5,0.41667],"down":false,"pressed":true}
        ]);
        let post = parse_motion_test(&body).unwrap();
        assert_eq!(post.cursor, Some(17));
        assert_eq!(post.press_id, 6);
        assert!(post.pointers[1].pressed);
        assert_eq!(post.pointers[1].pos, Some([0.5, 0.41667]));
    }

    #[test]
    fn invalid_motion_history_does_not_discard_the_current_pose() {
        let mut body: serde_json::Value = serde_json::from_str(&body_with_hands()).unwrap();
        let hands = body["hands"].clone();
        body["motion"] = serde_json::json!([
            {"id": 5, "time": 100000000, "hands": hands, "left_grip": false},
            {"id": 6, "time": 110000000, "hands": body["hands"].clone(), "left_grip": true}
        ]);
        assert_eq!(parse_motion_test(&body).unwrap().motion.len(), 2);
        body["motion"][1]["id"] = 5.into();
        assert!(parse_motion_test(&body).unwrap().motion.is_empty());
        body["motion"][1]["id"] = 6.into();
        body["motion"][0]["time"] = 1.into();
        assert!(parse_motion_test(&body).unwrap().motion.is_empty());
        body["motion"][0]["time"] = 100000000.into();
        body["motion"][0]["hands"][0]["aim"]["q"] = serde_json::json!([0, 0, 0, 0]);
        assert!(parse_motion_test(&body).unwrap().motion.is_empty());
    }

    fn parse_motion_test(body: &serde_json::Value) -> Option<ImmersiveBody> {
        parse_immersive_body(body.to_string().as_bytes())
    }

    #[test]
    fn a_menu_is_a_panel_and_the_dominant_ray_on_it_is_the_pointer() {
        use input_hands::hands::{Hand, Pose};
        use input::pointer::{self, PointerId};
        let _guard = IMMERSIVE_TEST.lock().unwrap();
        clear_immersive();
        let old_menu = pointer::set_menu_up(true);
        let aim = |p: [f32; 3]| Hand { aim: Pose { q: [0.0, 0.0, 0.0, 1.0], p }, ok: 3, ..Hand::untracked() };
        let with = |id, epoch, rt: f32, right: [f32; 3]| ImmersivePose {
            hands: Some([aim([-0.2, 1.2, 0.0]), aim(right)]),
            pad: Some(input_hands::headset::PadSample { rt, ..Default::default() }),
            ..sample(id, epoch)
        };
        // The panel is placed 2 m ahead of the head (1.6 m up) on the first
        // sample; the right hand's ray straight ahead lands on its centre,
        // 0.4 m left of centre lands left of the middle.
        assert!(apply_immersive_sample(with(0, 0, 0.9, [0.0, 1.6, 0.0]), &[]));
        assert!(!pointer::take_edges(PointerId::Hand(1)).primary_pressed, "a held trigger cannot open a menu item");
        assert!(apply_immersive_sample(with(1, 0, 0.0, [0.0, 1.6, 0.0]), &[]));
        assert!(apply_immersive_sample(with(2, 0, 0.9, [0.0, 1.6, 0.0]), &[]));
        assert_eq!(pointer::pos(PointerId::Hand(1)), Some([0.5, 0.5]));
        assert!(pointer::take_edges(PointerId::Hand(1)).primary_pressed);
        assert_eq!(pointer::pos(PointerId::Hand(0)), None, "the left hand has no laser");
        assert!(crate::menu_panel::header().starts_with("x-h2-panel: 0.00000,1.60000,-2.00000,"));
        assert!(apply_immersive_sample(with(3, 0, 0.9, [-0.4, 1.6, 0.0]), &[]));
        let at = pointer::pos(PointerId::Hand(1)).unwrap();
        assert!(at[0] < 0.3 && (at[1] - 0.5).abs() < 1e-4, "{at:?}");
        assert!(!pointer::take_edges(PointerId::Hand(1)).primary_pressed, "a held trigger is one click");
        // A stale sample changes nothing.
        assert!(!apply_immersive_sample(with(1, 0, 0.0, [0.0, 1.6, 0.0]), &[]));
        assert_eq!(pointer::pos(PointerId::Hand(1)), Some(at));
        // A menu that closes drops the panel, even before a sample lands
        // (the answer to a rejected sample must not show a stale panel); a
        // disconnect the rays.
        pointer::set_menu_up(false);
        assert_eq!(crate::menu_panel::header(), "", "no menu up, no panel in the answer");
        assert!(apply_immersive_sample(with(4, 0, 0.0, [0.0, 1.6, 0.0]), &[]));
        assert_eq!(crate::menu_panel::header(), "");
        pointer::set_menu_up(true);
        assert!(apply_immersive_sample(with(5, 0, 0.0, [0.0, 1.6, 0.0]), &[]));
        clear_immersive();
        assert_eq!(pointer::pos(PointerId::Hand(1)), None);
        pointer::set_menu_up(old_menu);
        let _ = crate::menu_panel::drive(None, 0, ([0.0; 3], [0.0, 0.0, 0.0, 1.0]), [0, 0], None, [0.0; 2], None);
    }

    #[test]
    fn hands_and_pad_ride_the_post_and_a_lost_hand_never_refuses_it() {
        let body = body_with_hands();
        let pose = parse_immersive(body.as_bytes()).expect("parses with hands");
        let hands = pose.hands.expect("hands");
        assert_eq!(hands[0].grip.p, [-0.2, 1.2, -0.3]);
        assert_eq!(hands[0].v, [0.0, 0.0, -1.0]);
        assert_eq!(hands[1].ok, 3);
        let pad = pose.pad.expect("pad");
        assert_eq!((pad.b, pad.edge, pad.rt), (1, 2, 1.0));
        assert_eq!(pad.touch, 0, "a headset app that sends no touch reads none");
        // The capacitive touch rides the pad (the middle-finger gesture's).
        let touched = body.replace(r#""rg":0.9}"#, r#""rg":0.9,"touch":3}"#);
        let pad = parse_immersive(touched.as_bytes()).expect("parses with touch").pad.expect("pad");
        assert_eq!(pad.touch, input_hands::headset::touch::LEFT_TRIGGER | input_hands::headset::touch::LEFT_THUMB);
        // Old headsets post neither.
        let plain = parse_immersive(BODY.as_bytes()).unwrap();
        assert_eq!((plain.hands, plain.pad), (None, None));
        // A zero quaternion (a controller asleep): that hand is untracked,
        // the head still lands.
        let zero = body.replacen(r#""aim":{"q":[0,0,0,1]"#, r#""aim":{"q":[0,0,0,0]"#, 1);
        let asleep = parse_immersive(zero.as_bytes()).expect("the head lands");
        let hands = asleep.hands.unwrap();
        assert_eq!((hands[0].ok, hands[0].aim.q), (0, [0.0, 0.0, 0.0, 1.0]));
        assert_eq!(hands[1].ok, 3);
        // A velocity past f32 is an untracked hand too.
        let inf = body.replace(r#""v":[0,0,-1]"#, r#""v":[0,0,1e99]"#);
        assert_eq!(parse_immersive(inf.as_bytes()).unwrap().hands.unwrap()[0].ok, 0);
        // A malformed body or a bad pad: refused (400).
        let one = body.replace(r#""hands":["#, r#""hands":[null,"#);
        assert_eq!(parse_immersive(one.as_bytes()), None, "two hands or none");
        let bad_pad = body.replace(r#""lx":0.5"#, r#""lx":1e99"#);
        assert_eq!(parse_immersive(bad_pad.as_bytes()), None, "a stick past f32");
    }

    #[test]
    fn a_latched_post_stores_recentred_hands_and_feeds_the_pad() {
        let _g = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        clear_immersive();
        let headset = input_hands::headset::Headset::global();
        let mut pose = sample(1, 0);
        // Recentred at the head's height, so the eye-height clamp lifts nothing.
        pose.origin = Origin { yaw: std::f32::consts::FRAC_PI_2, p: [1.0, 1.6, 0.0] };
        let hand = |p: [f32; 3], v: [f32; 3]| {
            let at = input_hands::hands::Pose { q: [0.0, 0.0, 0.0, 1.0], p };
            input_hands::hands::Hand { grip: at, aim: at, v, w: [0.0; 3], ok: 3 }
        };
        // A hand at the origin's position, moving along LOCAL -Z.
        pose.hands = Some([hand([1.0, 1.6, 0.0], [0.0, 0.0, -1.0]); 2]);
        pose.pad = Some(input_hands::headset::PadSample { b: 1, edge: 2, rt: 1.0, ..Default::default() });
        assert!(apply_immersive(pose));
        let stored = input_hands::hands::current().expect("hands stored");
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(&stored[0].grip.p, &[0.0, 0.0, 0.0]), "at the recentre origin: {:?}", stored[0].grip.p);
        // Undoing a 90 degree yaw about +Y turns -Z to -X or +X: the speed stays, the heading turns.
        assert!(near(&stored[0].v, &[-1.0, 0.0, 0.0]) || near(&stored[0].v, &[1.0, 0.0, 0.0]), "{:?}", stored[0].v);
        assert!(stored[0].grip.q[1].abs() > 0.7, "orientation turned by the yaw: {:?}", stored[0].grip.q);
        assert!(headset.spoken(), "the pad reached the headset backend");
        // A stale sample (same id) neither moves the hands nor loses its taps.
        let mut stale = pose;
        stale.hands = Some([hand([5.0, 5.0, 5.0], [0.0; 3]); 2]);
        stale.pad = Some(input_hands::headset::PadSample { edge: 4, ..Default::default() });
        assert!(!apply_immersive(stale));
        assert_eq!(input_hands::hands::current().unwrap()[0].grip.p, stored[0].grip.p);
        clear_immersive();
        assert!(input_hands::hands::current().is_none(), "stopped: hands gone");
        assert!(!headset.spoken());
    }

    #[test]
    fn the_rumble_answer_header_names_both_motors() {
        let r = input::gamepad::Rumble { left_motor: 65535, right_motor: 0 };
        assert_eq!(rumble_header(r), "x-h2-rumble: 65535,0\r\n");
    }

    const BODY: &str = r#"{"mode":"immersive","head":{"q":[0,0,0,1],"p":[0,1.6,0]},
        "eyes":[{"q":[0,0,0,1],"p":[-0.03,1.6,0],"fov":[-0.8,0.7,0.75,-0.8]},
                {"q":[0,0,0,1],"p":[0.03,1.6,0],"fov":[-0.7,0.8,0.75,-0.8]}],
        "time":123456789,"id":7,"epoch":2,"origin":{"yaw":0.5,"p":[1,1.5,2]}}"#;

    #[test]
    fn an_immersive_post_parses_into_the_pose() {
        let pose = parse_immersive(BODY.as_bytes()).expect("parses");
        assert_eq!((pose.id, pose.epoch, pose.time), (7, 2, 123456789));
        assert_eq!(pose.eyes[1].p, [0.03, 1.6, 0.0]);
        assert_eq!(pose.eyes[1].fov, [-0.7, 0.8, 0.75, -0.8]);
        assert_eq!(pose.origin, Origin { yaw: 0.5, p: [1.0, 1.5, 2.0] });
        assert!(is_immersive(BODY.as_bytes()));
        // The head-look forms are not immersive posts.
        assert_eq!(parse_immersive(br#"{"yaw":0.1,"pitch":0.0}"#), None);
        // Unusable numbers are refused, not latched.
        let bad = BODY.replace("[-0.8,0.7,0.75,-0.8]", "[0.8,0.7,0.75,-0.8]");
        assert_eq!(parse_immersive(bad.as_bytes()), None, "left past right");
        let zero = BODY.replacen("[0,0,0,1]", "[0,0,0,0]", 1);
        assert_eq!(parse_immersive(zero.as_bytes()), None, "a zero quaternion");
        let missing = BODY.replace(r#""eyes""#, r#""eyez""#);
        assert_eq!(parse_immersive(missing.as_bytes()), None, "no eyes");
    }

    #[test]
    fn the_latch_keeps_the_newest_sample_and_the_epoch_rules() {
        let mut held = None;
        assert!(latch(&mut held, sample(5, 0)));
        assert!(!latch(&mut held, sample(5, 0)), "the same id");
        assert!(!latch(&mut held, sample(4, 0)), "a late older id");
        assert!(latch(&mut held, sample(6, 0)));
        // A recentre: the new epoch lands with its id starting over.
        assert!(latch(&mut held, sample(1, 1)));
        assert_eq!(held.unwrap().epoch, 1);
        // A sample from before the recentre is discarded.
        assert!(!latch(&mut held, sample(99, 0)));
        assert_eq!((held.unwrap().id, held.unwrap().epoch), (1, 1));
    }

    #[test]
    fn a_recentre_carries_its_origin_and_stop_forgets_the_pose() {
        let _g = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        clear_immersive();
        assert_eq!(immersive_pose(), None);
        assert!(apply_immersive(sample(3, 0)));
        let mut a = sample(1, 1);
        a.origin = Origin { yaw: 1.0, p: [2.0, 1.4, -1.0] };
        assert!(apply_immersive(a));
        assert_eq!(immersive_pose().unwrap().origin, a.origin);
        apply(PoseAction::Stop);
        assert_eq!(immersive_pose(), None, "the producer is gone");
    }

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

    #[cfg(feature = "gpu")]
    #[test]
    fn the_recentre_origin_is_the_eye_point_looking_forward() {
        let yaw = 0.5f32;
        let o = Origin { yaw, p: [1.0, 1.5, 2.0] };
        let mut pose = sample(1, 1);
        pose.origin = o;
        pose.head = XrPose { q: yaw_quat(yaw), p: o.p };
        // a metre ahead of the head at the recentre (its -Z, turned by yaw)
        let ahead = [o.p[0] - yaw.sin(), o.p[1], o.p[2] - yaw.cos()];
        pose.eyes[0].p = ahead;
        let r = draw_sample(&pose, pose.eyes.map(|eye| overscan_fov(eye.fov)), 0, 12.0, timeline::host_clock::Instant::now()).draw_pose;
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(&r.head.0, &[0.0, 0.0, 0.0, 1.0]), "{:?}", r.head.0);
        assert!(near(&r.head.1, &[0.0, 0.0, 0.0]), "{:?}", r.head.1);
        assert!(near(&r.eyes[0].1, &[0.0, 0.0, -1.0]), "{:?}", r.eyes[0].1);
        assert_eq!(r.eyes[0].2, overscan_fov(pose.eyes[0].fov));
    }

    #[test]
    fn the_eye_stays_between_the_crouch_and_half_a_metre_over_the_camera() {
        let limits = vr_tuning::EyeHeight { below_m: 0.67, above_m: 0.5, lift_m: 0.0 };
        assert_eq!(eye_lift_for(0.0, &limits), 0.0);
        assert!((eye_lift_for(0.1, &vr_tuning::EyeHeight { lift_m: 0.2, ..limits }) - 0.2).abs() < 1e-6);
        assert!((eye_lift_for(0.4, &vr_tuning::EyeHeight { lift_m: 0.2, ..limits }) - 0.1).abs() < 1e-6, "no higher than it may go");
        let height = |y: f32| y + eye_lift_for(y, &limits);
        assert_eq!(height(0.0), 0.0, "the camera stays the camera");
        assert_eq!(height(0.3), 0.3);
        assert_eq!(height(-0.4), -0.4);
        assert_eq!(height(1.6), 0.5, "a head 1.6 m over the origin rises no more than the limit");
        assert_eq!(height(-1.6), -0.67, "and sinks no lower than a crouched eye");
        assert_eq!(eye_lift_for(f32::NAN, &limits), 0.0);
    }

    #[test]
    fn a_recentre_taken_high_then_a_lowered_head_keeps_the_eye_at_or_above_crouch() {
        let limits = vr_tuning::EyeHeight::default();
        // Recentred with the head 1.6 m up: the origin is up there.
        let high = Origin { yaw: 0.0, p: [0.0, 1.6, 0.0] };
        for head_y in [1.6, 1.2, 0.6, 0.0, -0.5] {
            let rel = head_y - high.p[1];
            let lift = eye_lift_for(rel, &limits);
            assert!(rel + lift >= -limits.below_m - 1e-6, "head {head_y}: the eye is {} under the camera", rel + lift);
            assert!(rel + lift <= limits.above_m + 1e-6);
        }
        // The head lowered to the floor puts the unclamped eye 1.6 m down.
        assert!(eye_lift_for(0.0 - high.p[1], &limits) > 0.0);
        // The drawn lift reads the head and the origin the same way.
        let lift = rig_lift(&high, [0.0, 0.0, 0.0]);
        assert!((-1.6 + lift + limits.below_m).abs() < 1e-6);
    }

    #[test]
    fn the_lift_moves_the_hands_with_the_head() {
        let hand = input_hands::hands::Hand::default();
        let moved = lift_hands([hand, hand], 0.25);
        assert_eq!(moved[0].grip.p[1], hand.grip.p[1] + 0.25);
        assert_eq!(moved[1].aim.p[1], hand.aim.p[1] + 0.25);
    }

    #[test]
    fn the_eye_extent_fits_the_stream() {
        // The cap is the VR tuning's `stream.eye_cap`, 2064x2304 at 100.
        let at100 = |e| fit_extent(e, 100);
        assert_eq!(at100([0, 0]), [0, 0]);
        assert_eq!(at100([1680, 1760]), [1680, 1760]);
        // Quest 3's recommended 2064x2208 fits whole; a wider extent scales
        // down to the width cap, aspect kept.
        assert_eq!(at100([2064, 2208]), [2064, 2208]);
        assert_eq!(at100([4000, 2000]), [2064, 1032]);
        assert_eq!(at100([1000, 4000]), [576, 2304]);
        // The default is 125: the eye and its cap are a quarter wider.
        assert_eq!(eye_extent([0, 0]), [0, 0]);
        assert_eq!(eye_extent([2064, 2208]), [2580, 2760]);
        assert_eq!(eye_extent([3096, 3312]), [2580, 2760]);
        assert_eq!(eye_extent([5400, 5800]), [2580, 2770]);
        // The VR Resolution row scales the eye and its cap.
        assert_eq!(fit_extent([2064, 2208], 50), [1032, 1104]);
        assert_eq!(fit_extent([3096, 3312], 75), [1548, 1656]);
        // Two eyes side by side stay inside the headset decoder's frame
        // (`codec.c` MAX_W x MAX_H) at the tuning's largest cap and the
        // row's top choice, 125.
        let big = ::vr_tuning::Stream::MAX_EYE_CAP;
        assert!(2 * big[0] * 125 / 100 <= 8192 && big[1] * 125 / 100 <= 4608);
        // and under HEVC level 6.2's luma sample count.
        assert!(u64::from(2 * big[0] * 125 / 100) * u64::from(big[1] * 125 / 100) <= 35_651_584);
    }

    #[test]
    fn the_fov_is_widened_by_the_overscan_on_every_side() {
        let w = overscan_fov([-0.8, 0.7, 0.75, -0.8]);
        let margin = ::vr_tuning::get().stream.overscan_deg.to_radians();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(w[0], -0.8 - margin) && near(w[1], 0.7 + margin));
        assert!(near(w[2], 0.75 + margin) && near(w[3], -0.8 - margin));
        // a huge fov stays where a tangent is finite, and still valid
        let big = overscan_fov([-1.5, 1.5, 1.5, -1.5]);
        assert!(big.iter().all(|a| a.abs() <= ::xr_projection::FOV_LIMIT));
        let mut pose = sample(1, 1);
        pose.eyes[0].fov = big;
        assert!(pose.valid());
    }

    #[test]
    fn the_widened_extent_keeps_the_pixel_size_within_the_cap() {
        let fov = [-0.8, 0.7, 0.75, -0.8];
        assert_eq!(overscan_extent([0, 0], fov), [0, 0]);
        let [w, h] = overscan_extent([1000, 1000], fov);
        assert!(w > 1000 && h > 1000);
        // the tangent span grew by the same ratio as the pixels
        let wide = overscan_fov(fov);
        let ratio = (wide[1].tan() - wide[0].tan()) / (fov[1].tan() - fov[0].tan());
        assert!((w as f32 / 1000.0 - ratio).abs() < 1e-3);
        // and the stream cap still holds
        let [cw, ch] = eye_extent(overscan_extent([2064, 2208], [-0.9, 0.9, 0.9, -0.9]));
        let cap = eye_cap(::frame_types::vr_resolution::get());
        assert!(cw <= cap[0] && ch <= cap[1] && cw % 2 == 0 && ch % 2 == 0);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_record_carries_the_widened_fov_and_round_trips() {
        let pose = sample(3, 1);
        let rec = crate::render_record::RenderRecord {
            pose: crate::head_eyes::record_pose(local_pose(&pose, pose.eyes.map(|eye| overscan_fov(eye.fov)))),
            mode: crate::render_record::Mode::Immersive,
            ..Default::default()
        };
        let want = overscan_fov(pose.eyes[0].fov);
        let e = &rec.pose.eyes[0];
        assert_eq!([e.left, e.right, e.up, e.down], want);
        let back = crate::render_record::decode_body(&crate::render_record::encode_body(&rec))
            .expect("decodes");
        let e = &back.pose.eyes[0];
        assert_eq!([e.left, e.right, e.up, e.down], want);
    }
    fn bench_head(yaw: f32) -> XrPose {
        XrPose { q: yaw_quat(yaw), p: [0.0, 0.0, 0.0] }
    }

    #[test]
    fn derived_eyes_stand_half_an_ipd_either_side_along_the_heads_right() {
        let s = BenchSample { head: bench_head(0.0), ipd: Some(0.07), ..BenchSample::default() };
        let pose = bench_sample(s, 1, 1);
        assert!(pose.valid());
        assert_eq!(pose.eyes[0].p, [-0.035, 0.0, 0.0]);
        assert_eq!(pose.eyes[1].p, [0.035, 0.0, 0.0]);
        assert_eq!(pose.eyes[0].fov, bench_fov());
        assert_eq!(pose.extent, BENCH_EXTENT);
        // Turned 90 degrees left, the head's right is the LOCAL -z axis's side:
        // the eyes part along the rotated right, not along x.
        let turned = bench_sample(BenchSample { head: bench_head(std::f32::consts::FRAC_PI_2), ..s }, 1, 1);
        let gap = [0, 1, 2].map(|i| turned.eyes[1].p[i] - turned.eyes[0].p[i]);
        assert!(gap[0].abs() < 1e-6 && (gap[2].abs() - 0.07).abs() < 1e-6, "{gap:?}");
        assert!((gap.iter().map(|v| v * v).sum::<f32>().sqrt() - 0.07).abs() < 1e-6);
    }

    #[test]
    fn given_eyes_are_kept_and_a_zero_quaternion_is_not_valid() {
        let eye = EyePose { q: [0.0, 0.0, 0.0, 1.0], p: [1.0, 2.0, 3.0], fov: [-0.5, 0.5, 0.5, -0.5] };
        let pose = bench_sample(BenchSample { head: bench_head(0.0), eyes: Some([eye, eye]), ..Default::default() }, 2, 9);
        assert_eq!((pose.epoch, pose.id, pose.eyes[1].p), (2, 9, [1.0, 2.0, 3.0]));
        let zero = bench_sample(BenchSample { head: XrPose { q: [0.0; 4], p: [0.0; 3] }, ..Default::default() }, 1, 1);
        assert!(!zero.valid());
    }

    #[test]
    fn a_later_bench_post_lands_over_the_held_pose_and_clear_forgets() {
        let _g = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        clear_immersive();
        let (first, took) = post_bench(BenchSample { head: bench_head(0.0), ..Default::default() });
        assert!(took);
        let (second, took) = post_bench(BenchSample { head: bench_head(0.5), ..Default::default() });
        assert!(took && second.epoch > first.epoch && second.id > first.id);
        assert_eq!(immersive_pose().map(|p| p.id), Some(second.id));
        clear_immersive();
        assert!(immersive_pose().is_none());
    }

    /// A cable pulled closes the headset's `adb reverse` socket: the
    /// connection that was posting poses ends, and its pose, hands and
    /// pad are released at once, not a second later.
    #[test]
    fn the_last_posting_connection_ending_releases_the_input() {
        let _g = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        close();
        clear_immersive();
        let port = crate::head_pose_adb::test_port();
        open(port, false, "test").unwrap();
        let post = |stream: &mut TcpStream, id: u64| {
            let body = BODY.replace("\"id\":7", &format!("\"id\":{id}"));
            let request = format!(
                "POST /pose HTTP/1.1\r\nhost: x\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = [0u8; 12];
            stream.read_exact(&mut answer).unwrap();
            assert_eq!(&answer, b"HTTP/1.1 204");
        };
        let mut old = TcpStream::connect(("127.0.0.1", port)).unwrap();
        post(&mut old, 1);
        assert!(immersive_pose().is_some());
        // A reconnect posts on its own connection before the old one drops:
        // nothing is released.
        let mut new = TcpStream::connect(("127.0.0.1", port)).unwrap();
        post(&mut new, 2);
        drop(old);
        std::thread::sleep(Duration::from_millis(200));
        assert!(immersive_pose().is_some(), "an old connection ending took the new one's pose");
        drop(new);
        let released = (0..60).any(|_| {
            std::thread::sleep(Duration::from_millis(25));
            immersive_pose().is_none()
        });
        assert!(released, "the last posting connection ended and the pose was kept");
        close();
    }

    /// A client replacing another gets a stream of its own: its frames keep
    /// coming for as long as its receipts do, whatever the replaced client
    /// left in the ring or did to the encoder's epoch.
    #[cfg(all(feature = "head-eyes", target_os = "macos"))]
    #[test]
    fn a_replacing_wire_client_receives_frames_while_it_receives() {
        use crate::eye_wire::{self, FromApp, Kind};
        let _g = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        close();
        let port = crate::head_pose_adb::test_port();
        open(port, false, "test").unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let encoder = {
            let stop = stop.clone();
            thread::spawn(move || {
                let mut session = None;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    if crate::head_eyes::wants() {
                        crate::head_eyes::fake_encode(&mut session);
                    }
                    thread::sleep(Duration::from_millis(8));
                }
            })
        };
        // One client: the upgrade, the hello, then each frame's header and
        // slices, a RECEIVED for each frame and a PONG for each ping.
        let client = |frames: usize| -> (usize, TcpStream) {
            let mut wire = TcpStream::connect(("127.0.0.1", port)).unwrap();
            wire.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
            wire.write_all(b"GET /eyes/wire HTTP/1.1\r\nhost: x\r\nupgrade: h2-eye-wire/1\r\nconnection: upgrade\r\n\r\n").unwrap();
            let mut reader = BufReader::new(wire.try_clone().unwrap());
            let mut status = String::new();
            reader.read_line(&mut status).unwrap();
            assert!(status.starts_with("HTTP/1.1 101"), "{status}");
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
            }
            let mut got = 0;
            let mut first_key = None;
            while got < frames {
                let mut head = [0u8; eye_wire::HEADER_LEN];
                if reader.read_exact(&mut head).is_err() {
                    break;
                }
                let h = eye_wire::Header::parse(&head);
                let mut payload = vec![0; h.len as usize];
                reader.read_exact(&mut payload).unwrap();
                match Kind::from_u8(h.kind) {
                    Some(Kind::Frame) => {
                        let f = eye_wire::parse_frame(&payload).expect("a frame header");
                        first_key.get_or_insert(f.flags & eye_wire::FRAME_KEY != 0);
                        got += 1;
                        let receipt = FromApp::Received { seq: f.seq, t_first_ns: 1, t_done_ns: 2 };
                        wire.write_all(&eye_wire::encode_from_app(&receipt)).unwrap();
                    }
                    Some(Kind::Ping) => {
                        let id = u32::from_le_bytes(payload[..4].try_into().unwrap());
                        let server_ns = u64::from_le_bytes(payload[8..16].try_into().unwrap());
                        let pong = FromApp::Pong { id, server_ns, client_recv_ns: 5, client_send_ns: 6 };
                        wire.write_all(&eye_wire::encode_from_app(&pong)).unwrap();
                    }
                    _ => {}
                }
            }
            assert_ne!(first_key, Some(false), "the first frame a client gets is a key");
            (got, wire)
        };
        // The first client reads a few frames, then its socket is left open
        // and unread (as an adb reverse tunnel leaves a dead app's).
        let (first, _left_open) = client(3);
        let (second, _) = client(12);
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        encoder.join().unwrap();
        close();
        assert!(first >= 3, "the first client streams");
        assert!(second >= 10, "the replacing client got {second} frames, not a stream");
    }
}
