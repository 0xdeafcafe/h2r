//! The eye stream's zero-copy route (docs/extensions/game/vr-head-look.md,
//! "Latency"): when the eye read's sink lends an IOSurface
//! ([`gfx::readback::RowSink::surface`], the in-process encoder's pool
//! buffer), the NV12 pass writes the picture's planes into it on the GPU
//! ([`gfx::nv12::Nv12Pass::convert_into`]) and the read is done when that
//! submission is: no staging copy, no map, no row copy on the CPU.
//!
//! The readback stays the fallback: a sink that lends no surface, a
//! device that cannot wrap one (not Metal, no unified memory; then the
//! route is off for the process, said once), or `H2_VR_EYE_READBACK=1`.

use std::sync::atomic::{AtomicBool, Ordering};

use gfx::readback::{IoSurface, RowSink};

/// What became of a read's sink.
// Only the macOS `convert` (and the tests) use it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Outcome {
    /// The pass writing the sink's surface is submitted: the read waits
    /// for it (`PipelinedReader::start_surface`).
    Submitted(Box<dyn RowSink>),
    /// No surface was written: the sink (if any) goes to the readback.
    Declined(Option<Box<dyn RowSink>>),
}

/// A surface of a depth (NV12, P010) could not be wrapped or written once:
/// the route is off for that depth for the process.
static FAILED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

// Only the macOS `convert` (and the tests) use it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn failed_at(depth: gfx::nv12::Depth) -> &'static AtomicBool {
    &FAILED[usize::from(depth == gfx::nv12::Depth::Ten)]
}

/// `H2_VR_EYE_READBACK=1` keeps the readback (the A/B switch).
fn forced_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| off_by(std::env::var("H2_VR_EYE_READBACK").ok().as_deref()))
}

fn off_by(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "true" | "on" | "yes"))
}

/// Whether the zero-copy route was taken for any frame and is still on.
pub fn active() -> bool {
    !FAILED.iter().all(|f| f.load(Ordering::Relaxed)) && !forced_off()
}

/// The route's decision for one read: with the route `off`, or a sink
/// that lends no surface of `size`, the sink goes on to the readback;
/// else `write` puts the picture into the lent surface, and on its error
/// the sink is told [`RowSink::unwritten`] and the error comes back too.
// Only the macOS `convert` (and the tests) use it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn route(
    sink: Option<Box<dyn RowSink>>,
    size: (u32, u32),
    depth: gfx::nv12::Depth,
    off: bool,
    write: impl FnOnce(IoSurface) -> Result<(), String>,
) -> (Outcome, Option<String>) {
    let Some(mut sink) = sink else { return (Outcome::Declined(None), None) };
    if off {
        return (Outcome::Declined(Some(sink)), None);
    }
    let Some(surface) = sink.surface(size, depth) else { return (Outcome::Declined(Some(sink)), None) };
    match write(surface) {
        Ok(()) => (Outcome::Submitted(sink), None),
        Err(why) => {
            sink.unwritten();
            (Outcome::Declined(Some(sink)), Some(why))
        }
    }
}

/// [`route`] for the stream texture `src` through `warp` into a picture
/// of `size` (the warp's output) on `ctx`'s device.
#[cfg(target_os = "macos")]
pub(crate) fn convert(
    ctx: &gfx::GfxContext,
    pass: &mut gfx::nv12::Nv12Pass,
    src: &wgpu::Texture,
    warp: &gfx::foveation::Warp,
    size: (u32, u32),
    depth: gfx::nv12::Depth,
    sink: Option<Box<dyn RowSink>>,
) -> Outcome {
    let off = failed_at(depth).load(Ordering::Relaxed) || forced_off();
    let (outcome, failed) = route(sink, size, depth, off, |surface| {
        // SAFETY: the sink keeps the surface's picture until it is told
        // `written` (after this submission is done) or `unwritten`.
        let planes = unsafe { gfx::surface::nv12_planes(&ctx.device, surface, size, depth) }?;
        pass.convert_into(ctx, src, warp, &planes)
    });
    if let Some(why) = failed
        && !failed_at(depth).swap(true, Ordering::Relaxed)
    {
        eprintln!("head eyes: zero-copy {depth:?} off ({why}); the eyes are read back");
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Sink {
        lends: bool,
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl RowSink for Sink {
        fn take(&mut self, _: &[u8], _: (u32, u32)) -> bool {
            false
        }

        fn surface(&mut self, _: (u32, u32), _: gfx::nv12::Depth) -> Option<IoSurface> {
            self.calls.lock().unwrap().push("surface");
            self.lends.then(|| IoSurface(std::ptr::NonNull::dangling()))
        }

        fn unwritten(&mut self) {
            self.calls.lock().unwrap().push("unwritten");
        }
    }

    fn sink(lends: bool) -> (Option<Box<dyn RowSink>>, Arc<Mutex<Vec<&'static str>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (Some(Box::new(Sink { lends, calls: calls.clone() })), calls)
    }

    #[test]
    fn a_lent_surface_written_is_submitted() {
        let (s, calls) = sink(true);
        let (outcome, failed) = route(s, (8, 4), gfx::nv12::Depth::Eight, false, |_| Ok(()));
        assert!(matches!(outcome, Outcome::Submitted(_)));
        assert_eq!(failed, None);
        assert_eq!(*calls.lock().unwrap(), ["surface"]);
    }

    #[test]
    fn the_readback_takes_what_the_route_does_not() {
        // No sink: nothing to write into.
        assert!(matches!(route(None, (8, 4), gfx::nv12::Depth::Eight, false, |_| unreachable!()).0, Outcome::Declined(None)));
        // Off: the sink is not even asked for a surface.
        let (s, calls) = sink(true);
        assert!(matches!(route(s, (8, 4), gfx::nv12::Depth::Eight, true, |_| unreachable!()).0, Outcome::Declined(Some(_))));
        assert!(calls.lock().unwrap().is_empty());
        // A sink that lends none (another size, an empty pool).
        let (s, calls) = sink(false);
        assert!(matches!(route(s, (8, 4), gfx::nv12::Depth::Eight, false, |_| unreachable!()).0, Outcome::Declined(Some(_))));
        assert_eq!(*calls.lock().unwrap(), ["surface"]);
    }

    #[test]
    fn a_failed_write_gives_the_surface_back_and_says_why() {
        let (s, calls) = sink(true);
        let (outcome, failed) = route(s, (8, 4), gfx::nv12::Depth::Eight, false, |_| Err("no Metal".into()));
        assert!(matches!(outcome, Outcome::Declined(Some(_))));
        assert_eq!(failed.as_deref(), Some("no Metal"));
        assert_eq!(*calls.lock().unwrap(), ["surface", "unwritten"]);
    }

    #[test]
    fn the_switch_reads_the_usual_yes_values() {
        for on in ["1", "true", " on ", "yes"] {
            assert!(off_by(Some(on)), "{on}");
        }
        for off in [None, Some("0"), Some(""), Some("no")] {
            assert!(!off_by(off), "{off:?}");
        }
    }
}
