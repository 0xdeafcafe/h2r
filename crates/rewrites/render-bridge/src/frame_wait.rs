//! The vertical blank and the engine's frame wait, on the 60 Hz logical
//! clock, with no D3D device.
//!
//! Halo sets its vblank callback (`0x12b2a0`) in its vblank install
//! (`0x12b070`, [`crate::display`]), which keeps it as
//! [`crate::display::vblank_callback`] and not in a device. On the
//! Xbox the GPU interrupt calls it once per vblank as
//! `cdecl callback(D3DVBLANKDATA *)` (`{VBlank, Swap, Flags}`); it bumps the
//! 64-bit counter at `0x485AB0`. The frame wait `0x12b2e0` spins on that
//! counter until it reaches `[0x4E6398] - 1`.
//!
//! [`clocked_vblanks`] is a kernel periodic-source handler: it counts the
//! vblank and returns the callback as a guest interrupt, which the kernel
//! runs like the GPU's DPC between thread slices. [`register`] overrides
//! the frame wait: it calls `NtYieldExecution` until the counter arrives,
//! then produces the original's exit effects. The frame step's seal counts
//! for the vblank ([`swapped`]); no guest `Swap` runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use runtime::{CallConvention, CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, GuestInterrupt, TransferAbi};

/// `D3DVBLANKDATA::Flags` for the first vblank after a `Swap`.
const VBLANK_SWAPDONE: u32 = 1;
/// `NtYieldExecution`.
const NT_YIELD_EXECUTION: u32 = 238;
/// Diagnostic name of the vblank interrupt.
pub const VBLANK_SOURCE: &str = "vertical-blank callback";

/// The guest callback delivered by the periodic source.
pub const GUEST_CALLS: &[u32] = &[crate::display::VBLANK_CALLBACK];

/// Yields in a row with neither a vblank nor any logical time passing
/// after which the wait panics.
pub const MAX_IDLE_YIELDS: u32 = 100_000;
/// Logical time (100 ns ticks) the wait lets pass with no vblank before it
/// panics: two seconds.
pub const MAX_VBLANK_GAP: u64 = 20_000_000;
/// Vblanks one wait may be short by.
pub const MAX_VBLANKS: i64 = 600;

static VBLANKS: AtomicU32 = AtomicU32::new(0);
static SWAPS: AtomicU32 = AtomicU32::new(0);
static SWAPPED: AtomicBool = AtomicBool::new(false);

static ON_SWAP: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Counts one `Swap`: the frame step sealed a frame. It is the frame
/// clock's tick (`timeline::frame`): models the object worker publishes
/// become resident, and compiled pipelines visible, at the frame after
/// (`gfx::compile::Pending::previous_frame`). Then runs the [`on_swap`]
/// callback.
pub fn swapped() {
    timeline::frame();
    SWAPS.fetch_add(1, Ordering::Relaxed);
    SWAPPED.store(true, Ordering::Relaxed);
    if let Some(f) = ON_SWAP.get() {
        f();
    }
}

/// Sets what runs after each `Swap` (the game's present count). Once.
pub fn on_swap(f: fn()) {
    let _ = ON_SWAP.set(f);
}

/// `Swap`s so far.
pub fn swaps() -> u32 {
    SWAPS.load(Ordering::Relaxed)
}

/// Whether the frame clock (`timeline::frames`) is behind the `Swap`
/// count. Every `Swap` ticks it ([`swapped`]), so it never is unless a
/// `Swap` stopped ticking it.
pub fn clock_behind(frames: u64, swaps: u32) -> bool {
    frames < u64::from(swaps)
}

/// Bounds a wait for the next frame boundary: what a worker publishes is
/// resident, and a compiled pipeline visible, at the frame after
/// (`gfx::compile::Pending::previous_frame`). A frame clock behind the
/// `Swap` count ([`clock_behind`]) holds `what` back for good, so the
/// stage would draw nothing with no error: that stops the frame by name.
pub fn check_clock(what: impl std::fmt::Display) {
    let (frames, swaps) = (timeline::frames(), swaps());
    if clock_behind(frames, swaps) {
        panic!("one_frame: {what}: timeline::frames() {frames} is behind {swaps} Swaps");
    }
}

/// The first stage of the game views' frame that had work and drew none
/// of it because its map's resources were not resident yet: a load still
/// in flight, models published but not yet resident, or pipelines still
/// compiling. Retail reads its geometry cache inside the frame and never
/// presents a game view without its objects or sky, so such a frame is
/// not the scene; `render.spawn_view` and `render.view` answer only after
/// a frame with none ([`held`]).
static HELD: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// The game views' frame starts (`one_frame`): no stage held back yet.
pub fn begin_views() {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// `stage` had work in this frame and drew none of it while its map's
/// resources load. The first stage held is kept.
pub fn hold(stage: &'static str) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_none() {
        *held = Some(stage);
    }
}

/// What the render thread's planning held back in the newest frame it
/// planned (docs/rewrites/frame-scene/frame-scene.md, "6.1 Object planning
/// on the render thread"): that frame's number and the first stage held.
static PLANNED: std::sync::Mutex<Planned> = std::sync::Mutex::new(Planned { frame: 0, held: None });

/// The newest planned frame and the first stage held in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Planned {
    frame: u64,
    held: Option<&'static str>,
}

impl Planned {
    /// A newer frame replaces what an older one held; within a frame the
    /// first stage held is kept; an older frame changes nothing.
    fn note(&mut self, frame: u64, stage: &'static str, held: bool) {
        if frame > self.frame {
            *self = Planned { frame, held: None };
        }
        if frame == self.frame && held && self.held.is_none() {
            self.held = Some(stage);
        }
    }
}

/// The render thread planned frame `frame`'s `stage`: `held` when it drew
/// none of its work while resources load.
pub fn planned(frame: u64, stage: &'static str, held: bool) {
    PLANNED.lock().unwrap_or_else(|e| e.into_inner()).note(frame, stage, held);
}

/// The first stage held back since the game views' frame started, else
/// the first the render thread held back in the newest frame it planned
/// ([`planned`]).
pub fn held() -> Option<&'static str> {
    let own = *HELD.lock().unwrap_or_else(|e| e.into_inner());
    own.or_else(|| PLANNED.lock().unwrap_or_else(|e| e.into_inner()).held)
}

/// The periodic-source handler (`kernel::periodic::Handler`, boxed by the
/// caller): counts the vblank (and `missed` dropped periods) and returns
/// the guest callback with its record at `scratch`. No callback set yet:
/// counted, nothing to call.
pub fn clocked_vblanks()
-> impl FnMut(&mut Guest, u32, u64) -> Result<Option<GuestInterrupt>, GuestFault> + Send + 'static {
    move |guest, scratch, missed| {
        let missed = u32::try_from(missed).unwrap_or(u32::MAX);
        let vblank = VBLANKS.fetch_add(missed.wrapping_add(1), Ordering::Relaxed).wrapping_add(missed).wrapping_add(1);
        let flags = if SWAPPED.swap(false, Ordering::Relaxed) { VBLANK_SWAPDONE } else { 0 };
        let callback = crate::display::vblank_callback();
        if callback == 0 {
            return Ok(None);
        }
        for (i, w) in [vblank, swaps(), flags].into_iter().enumerate() {
            guest.set_u32(scratch.wrapping_add(4 * i as u32), w)?;
        }
        Ok(Some(GuestInterrupt {
            target: callback,
            args: vec![scratch],
            convention: CallConvention::Cdecl,
            thread: None,
            coalesce: false,
            name: VBLANK_SOURCE,
        }))
    }
}

/// Halo 2's frame wait and the words it reads and writes.
#[derive(Clone, Copy, Debug)]
struct Halo2;

impl Halo2 {
    const ENTRY: u32 = 0x0012_b2e0;
    /// The vblank counter the callback increments.
    const COUNTER: u32 = 0x0048_5ab0;
    /// The counter value the wait is for.
    const TARGET: u32 = 0x004e_6398;
    /// Written with the counter + 1 on entry.
    const ENTRY_COUNT: u32 = 0x004e_63a8;
    /// Written with the counter + 1 on exit.
    const EXIT_COUNT: u32 = 0x004e_63b0;
    /// Signed word read on exit.
    const FRAME_GATE: u32 = 0x004e_63b8;
    /// Byte written on exit.
    const LATE_FLAG: u32 = 0x004e_63bc;
}

const NAME: &str = "engine frame wait (0x12b2e0)";

/// One wait in progress.
#[derive(Clone, Copy)]
struct Wait {
    /// CPU after the wait's own frame is popped.
    saved: CpuAbi,
    ret_pc: u32,
    last: Option<i64>,
    idle: u32,
    time: Option<u64>,
    since: Option<u64>,
}

/// Overrides the engine frame wait.
pub fn register(dispatch: &mut Dispatch) {
    let _ = dispatch.register_override(Halo2::ENTRY, NAME, move |cpu, ctx, _| {
        let ret_pc = ctx.memory().u32(cpu.esp)?;
        let mut saved = *cpu;
        saved.esp = cpu.esp.wrapping_add(4);
        let start = read_i64(ctx, Halo2::COUNTER)?;
        write_i64(ctx, Halo2::ENTRY_COUNT, start.wrapping_add(1))?;
        step(cpu, ctx, Wait { saved, ret_pc, last: None, idle: 0, time: None, since: None })
    });
}

fn step(cpu: &mut CpuAbi, ctx: &mut ExecCtx, mut w: Wait) -> Result<TransferAbi, GuestFault> {
    let counter = read_i64(ctx, Halo2::COUNTER)?;
    let target = read_i64(ctx, Halo2::TARGET)?;
    let goal = target.wrapping_sub(1);
    if counter >= goal {
        return finish(cpu, ctx, &w, counter, target);
    }
    let short = goal.wrapping_sub(counter);
    if w.last.is_none() && short > MAX_VBLANKS {
        unimplemented!("{NAME}: the counter ({counter}) is {short} vblanks short of {goal}");
    }
    let now = ctx.runtime().guest_time();
    if w.last != Some(counter) {
        w.idle = 0;
        w.last = Some(counter);
        w.since = now;
    } else if now.is_some() && now > w.time {
        w.idle = 0;
    } else {
        w.idle += 1;
    }
    w.time = now;
    if let (Some(now), Some(since)) = (now, w.since)
        && now.saturating_sub(since) > MAX_VBLANK_GAP
    {
        unimplemented!("{NAME}: {} ticks without a vblank (counter {counter}, waiting for {goal})", now - since);
    }
    if w.idle >= MAX_IDLE_YIELDS {
        unimplemented!("{NAME}: {MAX_IDLE_YIELDS} yields without a vblank (counter {counter}, waiting for {goal})");
    }
    if crate::display::vblank_callback() == 0 {
        unimplemented!("{NAME}: no vblank callback is set (counter {counter}, waiting for {goal})");
    }
    // Give the CPU up: other threads run, or the clock moves to the next
    // deadline, whose vblank the kernel delivers before this thread's next
    // slice.
    let runtime = Arc::clone(ctx.runtime());
    let mut guard = runtime.memory();
    *cpu = w.saved;
    let token = runtime::kernel::function_token(NT_YIELD_EXECUTION);
    ctx.call_guest(cpu, &mut guard, token, move |cpu, ctx| step(cpu, ctx, w))
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, w: &Wait, counter: i64, target: i64) -> Result<TransferAbi, GuestFault> {
    let n = counter.wrapping_add(1);
    write_i64(ctx, Halo2::EXIT_COUNT, n)?;
    let d = n.wrapping_sub(target);
    let eax = if d < 0 { 0 } else { d.min(0x7fff) as u32 };
    let gate = {
        let m = ctx.memory();
        i16::from_le_bytes([m.u8(Halo2::FRAME_GATE)?, m.u8(Halo2::FRAME_GATE.wrapping_add(1))?])
    };
    let late = gate > 0 && eax as u16 == 0;
    ctx.memory().set_u8(Halo2::LATE_FLAG, late as u8)?;
    *cpu = w.saved;
    cpu.eax = eax;
    cpu.ecx = (d >> 32) as u32;
    cpu.edx = counter as u32;
    Ok(TransferAbi::ret(w.ret_pc))
}

fn read_i64(ctx: &mut ExecCtx, addr: u32) -> Result<i64, GuestFault> {
    let m = ctx.memory();
    let lo = m.u32(addr)? as u64;
    let hi = m.u32(addr.wrapping_add(4))? as u64;
    Ok((hi << 32 | lo) as i64)
}

fn write_i64(ctx: &mut ExecCtx, addr: u32, v: i64) -> Result<(), GuestFault> {
    let mut m = ctx.memory();
    m.set_u32(addr, v as u32)?;
    m.set_u32(addr.wrapping_add(4), (v >> 32) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `Swap` ticks the frame clock: without it, models published by
    /// the object worker never become resident and no compiled pipeline
    /// is ever visible, so the sky and every object silently draw
    /// nothing.
    #[test]
    fn a_swap_ticks_the_frame_clock() {
        let (frames_before, swaps_before) = (timeline::frames(), swaps());
        swapped();
        assert!(timeline::frames() > frames_before);
        assert!(swaps() > swaps_before);
    }

    /// A frame clock behind the `Swap` count (left at 0 while frames
    /// swap) is named; one level with it, or ahead (tests tick it too),
    /// is a wait that ends at the next `Swap`.
    #[test]
    fn a_frame_clock_behind_the_swaps_stops_the_wait() {
        assert!(!clock_behind(0, 0));
        assert!(!clock_behind(902, 902));
        assert!(!clock_behind(903, 902));
        assert!(clock_behind(0, 902));
        swapped();
        check_clock("a wait for the next Swap");
    }

    /// The first stage held back is kept until the next game views'
    /// frame clears it.
    #[test]
    fn a_held_stage_lasts_until_the_next_frame() {
        begin_views();
        assert_eq!(held(), None);
        hold("objects");
        hold("sky");
        assert_eq!(held(), Some("objects"));
        begin_views();
        assert_eq!(held(), None);
    }

    /// The render thread's hold lasts until it plans a newer frame without
    /// one; an older frame's plan, arriving late, changes nothing.
    #[test]
    fn a_planned_hold_lasts_until_a_newer_frame_plans_clean() {
        let mut p = Planned { frame: 0, held: None };
        p.note(5, "objects", false);
        assert_eq!(p, Planned { frame: 5, held: None });
        p.note(5, "objects", true);
        p.note(5, "sky", true);
        assert_eq!(p.held, Some("objects"), "the first held in the frame");
        p.note(4, "objects", false);
        assert_eq!(p.held, Some("objects"), "an older frame changes nothing");
        p.note(6, "objects", false);
        assert_eq!(p, Planned { frame: 6, held: None });
    }
}
