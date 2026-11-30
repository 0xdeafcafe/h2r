//! The first-person filter step `11eed0` as one Rust call
//! (docs/rewrites/engine/first-person-filters.md; phase 1c of
//! docs/rewrites/sim-rewrite.md).
//!
//! `11eed0` moves one first-person axis — a position and its velocity —
//! toward a target in one tick: it snaps when the target is within a
//! tick's reach, and otherwise accelerates toward it under a speed and
//! an acceleration bound, wrapping across `[lo, hi]` when asked and
//! clamping into it. The first-person filter port
//! (`sim_physics::first_person::filters`, `166d75`) calls it four times
//! a seat, and its weapon-slot step once more; at each of those calls
//! [`run`] does the call's work in Rust and the port carries on at the
//! return site, with no guest transfer.
//!
//! The call's ABI: `esi` the velocity, `edi` the position, the speed
//! bound in `xmm5`, the wrap flag in `dl`, and five stack arguments —
//! the target, the tick length, the acceleration bound, `lo` and `hi`;
//! `al` answers whether it snapped, and `ret 14h` pops the arguments.
//!
//! The body is SSE and x87 mixed, and both are run on the `simd` and
//! `x87` crates — the same arithmetic the lifted code does — so every
//! result, every MXCSR and x87 status bit, the x87 registers it pops
//! and the last-instruction pointers it leaves are the guest's in every
//! rounding mode and precision. What a call leaves is exactly the
//! guest's: the velocity and position; the return address, the three
//! locals and the two argument slots it rewrites on the stack; `eax`
//! and `cl`, `xmm0` to `xmm4`, `xmm6` and `xmm7`; and the flags of its
//! closing `add esp, 0Ch`.
//!
//! It declines before writing anything, and the caller panics with
//! `anim filter: <reason>` (no guest call runs) when a read faults, when an emulated instruction would deliver an
//! unmasked exception, or when stack or output stores alias the inputs
//! used to plan the call or its instructions.
// The step itself, on gathered state, is guest-free (`crate::filter_step`).
pub use crate::filter_step::{Decline, FILTER, In, Out, step};
pub(crate) use crate::filter_step::FILTER_END;
#[allow(unused_imports)]
use crate::filter_step::*;
use crate::sim_native::Memory;
use crate::sim_native::spans::Spans;
use runtime::{CpuAbi, GuestFault};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// On by default: the kernel runs wherever the first-person filter port runs. Off
/// leaves the register-level path, the tests' reference.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

#[cfg(any(test, feature = "differential"))]
thread_local! {
    static OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Run `f` with the kernel forced on or off on this thread only, so a
/// differential test can hold the port with and without it at once
/// (tests and the `differential` feature only).
#[cfg(any(test, feature = "differential"))]
pub fn with<R>(on: bool, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(self.0));
        }
    }
    let _reset = Reset(OVERRIDE.with(|o| o.replace(Some(on))));
    f()
}

pub fn enabled() -> bool {
    #[cfg(any(test, feature = "differential"))]
    {
        if let Some(on) = OVERRIDE.with(|o| o.get()) {
            return on;
        }
    }
    ENABLED.load(Ordering::Relaxed)
}

/// Call counts since start, for timing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Calls the kernel ran.
    pub native: u64,
    /// Of those, calls that snapped to the target.
    pub snapped: u64,
}

static NATIVE: AtomicU64 = AtomicU64::new(0);
static SNAPPED: AtomicU64 = AtomicU64::new(0);

impl Stats {
    /// Publish the leaf calls in a committed first-person segment.
    pub(crate) fn record(&self) {
        if self.native != 0 {
            NATIVE.fetch_add(self.native, Ordering::Relaxed);
        }
        if self.snapped != 0 {
            SNAPPED.fetch_add(self.snapped, Ordering::Relaxed);
        }
    }
}

pub fn stats() -> Stats {
    Stats {
        native: NATIVE.load(Ordering::Relaxed),
        snapped: SNAPPED.load(Ordering::Relaxed),
    }
}

fn read<T>(r: Result<T, GuestFault>) -> Step<T> {
    r.map_err(|f| Decline::Fault { addr: f.addr, len: f.len as u32 })
}

/// A guest virtual span can share backing RAM with a different virtual
/// address. Compare physical byte ranges, including partial-word aliases,
/// one lookup per page (`sim_native::spans`): the body's text crosses
/// 0x11f000, and the loader maps each image page on its own.
fn physical(g: &impl Memory, addr: u32, size: usize) -> Step<Spans> {
    Spans::of(g, addr, size).ok_or(Decline::Fault { addr, len: size as u32 })
}

fn overlaps(a: &Spans, b: &Spans) -> bool {
    a.overlaps(b)
}

fn fpu_in(c: &CpuAbi) -> x87::abi::X87Abi {
    let x = &c.x87;
    x87::abi::X87Abi {
        st: x.st,
        control: x.control,
        status: x.status,
        tag: x.tag,
        opcode: x.opcode,
        instruction_pointer: x.instruction_pointer,
        data_pointer: x.data_pointer,
        instruction_selector: x.instruction_selector,
        data_selector: x.data_selector,
    }
}

/// What the scatter writes, decided before anything is written.
struct Plan {
    base: u32,
    out: Out,
    stores: StackStores,
    esi: u32,
    edi: u32,
    /// FOP of the path's last x87 instruction, read from the image.
    opcode: u16,
}

fn plan(c: &CpuAbi, g: &impl Memory, site: u32) -> Step<Plan> {
    // The body's `esp`: the call pushes the return address, the body
    // takes 12 bytes of locals.
    let base = c.esp.wrapping_sub(16);
    let stack = physical(g, base, WINDOW * 4)?;
    let velocity = physical(g, c.esi, 4)?;
    let position = physical(g, c.edi, 4)?;
    let code = physical(g, FILTER, (FILTER_END - FILTER) as usize)?;
    let half = physical(g, HALF, 4)?;
    let two = physical(g, TWO, 4)?;

    if overlaps(&stack, &velocity) || overlaps(&stack, &position) {
        return Err(Decline::Alias);
    }
    // The constants are gathered before the call pushes its return
    // address. Stores into code can also change later instructions.
    if overlaps(&stack, &half)
        || overlaps(&stack, &two)
        || [&stack, &velocity, &position].iter().any(|r| overlaps(r, &code))
    {
        return Err(Decline::Alias);
    }
    let mut window = [0u32; WINDOW];
    for (k, v) in window.iter_mut().enumerate().skip(TARGET) {
        *v = read(g.u32(base.wrapping_add(4 * k as u32)))?;
    }
    window[RETURN] = site;
    let input = In {
        velocity: read(g.u32(c.esi))?,
        position: read(g.u32(c.edi))?,
        window,
        xmm: c.xmm.map(u128::from_le_bytes),
        mxcsr: c.mxcsr,
        fpu: fpu_in(c),
        wrap: c.edx as u8 != 0,
        half: read(g.u32(HALF))?,
        two: read(g.u32(TWO))?,
    };
    let mut stores = StackStores::default();
    let out = step_with_stores(&input, &mut stores)?;
    let last = if out.snapped { SNAP_LAST } else { MOVE_LAST };
    let [op, modrm] = read(g.load::<2>(last))?;
    Ok(Plan {
        base,
        out,
        stores,
        esi: c.esi,
        edi: c.edi,
        opcode: (u16::from(op & 7) << 8) | u16::from(modrm),
    })
}

fn scatter(c: &mut CpuAbi, g: &mut impl Memory, p: &Plan) -> Result<(), GuestFault> {
    // The guest's stores in its order: the return address, the stack
    // slots, then the velocity and the position.
    let at = |k: usize| p.base.wrapping_add(4 * k as u32);
    g.set_u32(at(RETURN), p.out.window[RETURN])?;
    for &(slot, value) in &p.stores.entries[..p.stores.len] {
        g.set_u32(at(slot), value)?;
    }
    g.set_u32(p.esi, p.out.velocity)?;
    g.set_u32(p.edi, p.out.position)?;

    let (last, operand) = if p.out.snapped {
        (SNAP_LAST, SNAP_OPERAND)
    } else {
        (MOVE_LAST, MOVE_OPERAND)
    };
    let f = &p.out.fpu;
    c.x87.st = f.st;
    c.x87.status = f.status;
    c.x87.tag = f.tag;
    c.x87.instruction_pointer = last;
    c.x87.instruction_selector = 8;
    c.x87.opcode = p.opcode;
    c.x87.data_pointer = p.base.wrapping_add(operand);
    c.x87.data_selector = 16;
    for (r, v) in c.xmm.iter_mut().zip(p.out.xmm) {
        *r = v.to_le_bytes();
    }
    c.mxcsr = p.out.mxcsr;
    if let Some(eax) = p.out.sign {
        c.eax = eax;
    }
    c.eax = (c.eax & !0xff) | u32::from(p.out.snapped);
    c.ecx = (c.ecx & !0xff) | u32::from(p.out.snapped);
    // `add esp, 0Ch`, then `ret 14h`.
    crate::sim_physics::arithmetic(c, p.base, 12, false);
    c.esp = c.esp.wrapping_add(ARGS);
    Ok(())
}

/// The call to `11eed0` that returns to `site`, with its arguments
/// already on the stack at `esp`. `Ok(true)`: the kernel made the call
/// — the stack is popped past the arguments and the caller carries on at
/// `site`. `Ok(false)`: the kernel is switched off; the caller makes the
/// guest call. A decline panics `anim filter: <reason>`.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, site: u32) -> Result<bool, GuestFault> {
    let mut counts = Stats::default();
    let result = run_counted(c, g, site, &mut counts)?;
    counts.record();
    Ok(result)
}

/// The caller publishes the counts when it commits the segment.
pub(crate) fn run_counted(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    site: u32,
    counts: &mut Stats,
) -> Result<bool, GuestFault> {
    if !enabled() {
        return Ok(false);
    }
    let plan = match plan(c, g, site) {
        Ok(p) => p,
        Err(why) => unimplemented!("anim filter: {why}"),
    };
    scatter(c, g, &plan)?;
    counts.native += 1;
    counts.snapped += u64::from(plan.out.snapped);
    Ok(true)
}

#[cfg(test)]
mod tests;
