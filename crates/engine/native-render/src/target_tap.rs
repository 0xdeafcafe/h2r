//! `render.target`'s reader (docs/extensions/agent/agent-api-render-checks.md,
//! "render.target"): one frame-graph target, or the scene snapshot the
//! sorted handlers' layers sample as engine texture 17, read back from the
//! next frame that walks; and `render.reflection_probe`'s
//! (docs/extensions/agent/agent-api-render.md, "render.reflection_probe"):
//! a game view's live environment probe as a cross
//! (`frame_graph::probe::cross`). The agent arms a [`TapRequest`] ([`arm`]); the
//! walk answers it ([`pending`], [`answer`]) after the named stage or at the
//! frame's end, and the agent polls ([`take`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration};
use timeline::host_clock::Instant;

use frame_types::TargetRef;

/// What to read.
#[derive(Clone, Debug, PartialEq)]
pub enum TapSource {
    /// A frame-graph target, level 0.
    Target(TargetRef),
    /// The engine texture's target: only 17 (the scene snapshot) is kept.
    EngineTexture(u8),
    /// Game view `n`'s live environment probe (`frame_graph::probe`), its
    /// six faces at level 0 laid out as a cross, at the frame's end.
    Probe(u8),
}

/// One request: the source, and for a [`TapSource::Target`] the stage
/// (by name, its `nth` run of the frame, from 0) to read it after; `None`
/// reads it when the frame's last stage is done.
#[derive(Clone, Debug, PartialEq)]
pub struct TapRequest {
    pub source: TapSource,
    pub after_stage: Option<(String, usize)>,
}

/// A target's pixels, tightly packed RGBA8 rows.
#[derive(Clone, Debug, PartialEq)]
pub struct TapImage {
    pub size: (u32, u32),
    pub format: String,
    pub rgba: Vec<u8>,
}

/// The texture a request holds: the GPU's, or nothing without the `gpu` feature.
#[cfg(feature = "gpu")]
type Held = wgpu::Texture;
#[cfg(not(feature = "gpu"))]
type Held = ();

struct Armed {
    seq: u64,
    request: TapRequest,
    /// Runs of the named stage seen so far.
    seen: usize,
    /// The snapshot the frame took last, for an engine texture.
    held: Option<Held>,
    /// When it was armed, and how many frames had walked by then.
    at: Instant,
    walks: u64,
}

/// Frames the walk has finished: a request no frame answers while this
/// stands still is waiting on a renderer that is not drawing.
static WALKS: AtomicU64 = AtomicU64::new(0);

/// How long an armed request waits for any frame to walk before [`take`]
/// fails it with the reason.
pub const NO_WALK_AFTER: Duration = Duration::from_secs(5);

/// A frame's walk has finished (its end is where an end request answers).
pub(crate) fn walked() {
    WALKS.fetch_add(1, Ordering::Relaxed);
}

struct State {
    next: u64,
    armed: Option<Armed>,
    done: Option<(u64, Result<TapImage, String>)>,
}

static STATE: Mutex<State> = Mutex::new(State { next: 1, armed: None, done: None });

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The target a name gives: `scene_colour`, `previous_display`, `game:<n>`
/// or `game:<n>:<level>` (`n` decimal or `0x`, level from 1).
pub fn parse_target(name: &str) -> Result<TargetRef, String> {
    let number = |s: &str| -> Result<u8, String> {
        let n = match s.strip_prefix("0x") {
            Some(hex) => u8::from_str_radix(hex, 16),
            None => s.parse(),
        };
        n.map_err(|_| format!("{s:?} is not a target number (0..255, decimal or 0x)"))
    };
    match name {
        "scene_colour" => return Ok(TargetRef::SceneColour),
        "previous_display" => return Ok(TargetRef::PreviousDisplay),
        _ => {}
    }
    let mut parts = name.strip_prefix("game:").ok_or_else(|| bad_target(name))?.split(':');
    let target = number(parts.next().unwrap_or(""))?;
    match (parts.next(), parts.next()) {
        (None, _) => Ok(TargetRef::Game(target)),
        (Some(level), None) => Ok(TargetRef::GameLevel { target, level: number(level)? }),
        _ => Err(bad_target(name)),
    }
}

fn bad_target(name: &str) -> String {
    format!("{name:?} is not a target: scene_colour, previous_display, game:<n> or game:<n>:<level>")
}

/// Checks `request` can be answered at all.
pub fn check(request: &TapRequest) -> Result<(), String> {
    match &request.source {
        TapSource::EngineTexture(17) => {
            if request.after_stage.is_some() {
                return Err("engine_texture 17 is read at the frame's end (the snapshot the frame took last); stage applies to a target".into());
            }
            Ok(())
        }
        TapSource::EngineTexture(n) => Err(format!("engine_texture {n} is not readable; only 17 (the scene snapshot) is")),
        TapSource::Probe(_) if request.after_stage.is_some() => Err("a reflection probe is read at the frame's end".into()),
        TapSource::Probe(_) => Ok(()),
        TapSource::Target(TargetRef::SceneDepth) => Err("the scene depth is not a colour target".into()),
        TapSource::Target(TargetRef::None | TargetRef::Aux(_)) => Err("that target has no surface in the frame graph".into()),
        TapSource::Target(_) => Ok(()),
    }
}

/// Arms the next walking frame; replaces a request still waiting. The
/// request's number is [`take`]'s.
pub fn arm(request: TapRequest) -> Result<u64, String> {
    check(&request)?;
    let mut s = lock();
    let seq = s.next;
    s.next += 1;
    s.done = None;
    s.armed = Some(Armed { seq, request, seen: 0, held: None, at: Instant::now(), walks: WALKS.load(Ordering::Relaxed) });
    Ok(seq)
}

/// The request `seq`'s answer: `None` while its frame has not walked, and
/// `Err` when it was replaced or failed.
pub fn take(seq: u64) -> Option<Result<TapImage, String>> {
    take_at(seq, Instant::now())
}

fn take_at(seq: u64, now: Instant) -> Option<Result<TapImage, String>> {
    let mut s = lock();
    if s.done.as_ref().is_some_and(|(n, _)| *n == seq) {
        return s.done.take().map(|(_, r)| r);
    }
    if let Some(a) = s.armed.as_ref().filter(|a| a.seq == seq) {
        if now.saturating_duration_since(a.at) >= NO_WALK_AFTER && WALKS.load(Ordering::Relaxed) == a.walks {
            s.armed = None;
            return Some(Err(format!(
                "no frame walked in {} s: the renderer is not drawing (no window or H2_BOOT_GFX, or the run is stalled in a load)",
                NO_WALK_AFTER.as_secs()
            )));
        }
        return None;
    }
    Some(Err("a later render.target or render.reflection_probe replaced this one".into()))
}

/// Withdraws request `seq` (its caller gave up).
pub fn cancel(seq: u64) {
    let mut s = lock();
    if s.armed.as_ref().is_some_and(|a| a.seq == seq) {
        s.armed = None;
    }
}

/// Whether a request waits: the walk's one check.
pub(crate) fn waiting() -> bool {
    lock().armed.is_some()
}

#[cfg(feature = "gpu")]
/// The snapshot texture a frame took ([`crate::snapshot_gpu::Snapshots::take`]).
pub(crate) fn note_snapshot(view: &wgpu::TextureView) {
    if let Some(a) = lock().armed.as_mut().filter(|a| a.request.source == TapSource::EngineTexture(17)) {
        a.held = Some(view.texture().clone());
    }
}

/// What the walk should read now: after `stage` ran (`Some(name)`), or at
/// the frame's end (`None`). The request stays armed until [`answer`].
pub(crate) fn pending(stage: Option<&str>) -> Option<(u64, TapRequest, Option<Held>)> {
    let mut s = lock();
    let a = s.armed.as_mut()?;
    match (stage, &a.request.after_stage) {
        (Some(name), Some((want, nth))) if name == want => {
            let hit = a.seen == *nth;
            a.seen += 1;
            hit.then(|| (a.seq, a.request.clone(), None))
        }
        (None, None) => Some((a.seq, a.request.clone(), a.held.take())),
        (None, Some((want, nth))) => {
            // The frame is over and the stage never ran that often: no
            // later frame is the same, so answer now with why.
            let msg = format!("stage {want:?} ran {} time(s) in the frame; no run {nth} to read after", a.seen);
            let seq = a.seq;
            s.armed = None;
            s.done = Some((seq, Err(msg)));
            None
        }
        _ => None,
    }
}

/// The walk's answer to request `seq`.
pub(crate) fn answer(seq: u64, result: Result<TapImage, String>) {
    let mut s = lock();
    if s.armed.as_ref().is_some_and(|a| a.seq == seq) {
        s.armed = None;
        s.done = Some((seq, result));
    }
}

/// Texels of an RGBA8 or BGRA8 texture as RGBA rows.
#[cfg(feature = "gpu")]
pub(crate) fn rgba(format: wgpu::TextureFormat, mut bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    use wgpu::TextureFormat as F;
    match format {
        F::Rgba8Unorm | F::Rgba8UnormSrgb => Ok(bytes),
        F::Bgra8Unorm | F::Bgra8UnormSrgb => {
            for p in bytes.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            Ok(bytes)
        }
        other => Err(format!("a {other:?} target is not read back (RGBA8 or BGRA8 only)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(source: TapSource, after: Option<(&str, usize)>) -> TapRequest {
        TapRequest { source, after_stage: after.map(|(n, k)| (n.to_string(), k)) }
    }

    #[test]
    fn only_the_scene_snapshot_is_an_engine_texture() {
        assert!(check(&request(TapSource::EngineTexture(17), None)).is_ok());
        assert!(check(&request(TapSource::EngineTexture(3), None)).unwrap_err().contains("only 17"));
        assert!(check(&request(TapSource::Target(TargetRef::SceneDepth), None)).is_err());
        assert!(check(&request(TapSource::Target(TargetRef::SceneColour), Some(("layers", 0)))).is_ok());
        assert!(check(&request(TapSource::Probe(0), None)).is_ok());
        assert!(check(&request(TapSource::Probe(0), Some(("layers", 0)))).is_err());
    }

    #[test]
    fn a_stage_request_fires_at_its_nth_run_and_an_end_request_at_the_end() {
        // One test owns the static state.
        let seq = arm(request(TapSource::Target(TargetRef::SceneColour), Some(("layers", 1)))).unwrap();
        assert!(take(seq).is_none(), "waits for its frame");
        assert!(pending(Some("other")).is_none());
        assert!(pending(Some("layers")).is_none(), "run 0 is not the one");
        let (n, ..) = pending(Some("layers")).expect("run 1 fires");
        assert_eq!(n, seq);
        answer(n, Ok(TapImage { size: (1, 1), format: "Rgba8Unorm".into(), rgba: vec![1, 2, 3, 4] }));
        assert_eq!(take(seq).unwrap().unwrap().rgba, vec![1, 2, 3, 4]);

        let first = arm(request(TapSource::EngineTexture(17), None)).unwrap();
        let second = arm(request(TapSource::Target(TargetRef::SceneColour), None)).unwrap();
        assert!(take(first).unwrap().unwrap_err().contains("replaced"));
        assert!(take(second).is_none());
        assert!(waiting());
        cancel(second);
        assert!(!waiting());

        // A stage the frame never ran fails at the frame's end, with why.
        let seq = arm(request(TapSource::Target(TargetRef::SceneColour), Some(("never", 0)))).unwrap();
        assert!(pending(Some("layers")).is_none());
        assert!(pending(None).is_none());
        assert!(!waiting());
        let err = take(seq).unwrap().unwrap_err();
        assert!(err.contains("never") && err.contains("0 time"), "{err}");
    }

    #[test]
    fn a_request_no_frame_walks_for_fails_with_the_reason() {
        let seq = arm(request(TapSource::EngineTexture(17), None)).unwrap();
        let soon = Instant::now() + NO_WALK_AFTER / 2;
        assert!(take_at(seq, soon).is_none(), "still within the wait");
        let later = Instant::now() + NO_WALK_AFTER + Duration::from_secs(1);
        assert!(take_at(seq, later).unwrap().unwrap_err().contains("no frame walked"));
        assert!(!waiting(), "the failed request is withdrawn");

        // Once a frame has walked, the wait is on that frame, not a failure.
        let seq = arm(request(TapSource::EngineTexture(17), None)).unwrap();
        walked();
        assert!(take_at(seq, later).is_none());
        cancel(seq);
    }

    #[test]
    fn target_names_parse() {
        assert_eq!(parse_target("scene_colour"), Ok(TargetRef::SceneColour));
        assert_eq!(parse_target("game:19"), Ok(TargetRef::Game(19)));
        assert_eq!(parse_target("game:0x13"), Ok(TargetRef::Game(0x13)));
        assert_eq!(parse_target("game:5:1"), Ok(TargetRef::GameLevel { target: 5, level: 1 }));
        assert!(parse_target("game:").is_err());
        assert!(parse_target("game:1:2:3").is_err());
        assert!(parse_target("depth").is_err());
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn bgra_is_swapped_and_other_formats_are_refused() {
        assert_eq!(rgba(wgpu::TextureFormat::Bgra8Unorm, vec![1, 2, 3, 4]).unwrap(), vec![3, 2, 1, 4]);
        assert!(rgba(wgpu::TextureFormat::Rgba16Float, vec![]).is_err());
    }
}
