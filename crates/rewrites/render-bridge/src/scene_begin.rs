//! The scene passes' begin `0x00013450` in Rust (docs/graphics/render-loop.md,
//! "`render_scene_passes`"): `render_scene_passes` `0x0002bcd0` calls it
//! first, ECX at a 12-byte record (the pass counter, the mode, a depth
//! fraction). It returns AL 1 with a plain `ret`.
//!
//! The guest's body (Code, `0x00013450..0x00013629`):
//!
//! 1. The record to `0x004850c4..0x004850cc`; the combiner byte
//!    `[0x00485a74]` cleared.
//! 2. The depth range: `k = 1.0 / [0x00485ad8]`; near
//!    `[0x00485adc] = clamp(k * [0x00485ad4] * s)`, far
//!    `[0x00485ae0] = clamp(k * [0x00485ad8] * s)`, `s = [0x0045dd40]`,
//!    each clamped to `0..s` ([`clamp`]).
//! 3. Mode 1: the near is `clamp(fraction * k * s)`. Mode 2: the far is,
//!    then target `0x12` (`[0x004858b8] = 0x12`, `0x00014bc0(0x12, 0)` with
//!    AL 1, [`crate::target_bind::bind`]), the clear's prelude `0x00014ac0`
//!    under its gate ([`native_targets::prelude`]) and
//!    `D3DDevice_Clear(0, null, 0xf3, 0, 1.0, 0)`.
//! 4. The device's viewport depth range set to near and far and pushed
//!    (the device's `+0x1c10`, `+0x1c14`, dirty bit 2, `0x003f6190`), the
//!    body of the range push `0x00015720` too ([`push_range`]).
//! 5. `[0x004b8344] = 0`, the depth clip control `SetRenderState_Simple
//!    (0x00041d78, 0)`, then `[0x004075e0]`, `[0x004b6280]`, `[0x004b6284]`
//!    0, the bytes `[0x004b6290]`, `[0x004b6291]` 1 and `[0x004b893c]` 0.0.
//!
//! No guest body runs. A call this cannot make panics, named
//! `scene_begin: <cause>` or `depth_range_push: <cause>` (`host`, `unread`, `unwritable`, `device`, or
//! the target bind's). Counted `scene_begin_calls` and
//! `depth_range_push_calls`.

use std::sync::Arc;

use guest_layout::memory::{GuestMemory, MemFault};

use crate::native_targets::{self, unhandled, Arm, Host};

/// Where the record is copied: counter, mode, fraction.
pub const RECORD: u32 = 0x0048_50c4;
/// The combiner byte the begin clears (`engine::glow::COMBINER_BYTE`).
pub const COMBINER_BYTE: u32 = 0x0048_5a74;
/// The depth range's inputs and outputs.
pub const RANGE_NEAR_IN: u32 = 0x0048_5ad4;
pub const RANGE_FAR_IN: u32 = 0x0048_5ad8;
pub const RANGE_NEAR: u32 = 0x0048_5adc;
pub const RANGE_FAR: u32 = 0x0048_5ae0;
/// The view's target id (`view_setup::TARGET`) and mode 2's target.
pub const TARGET: u32 = 0x0048_58b8;
pub const MODE2_TARGET: u32 = 0x12;
/// Mode 2's clear: the D3D flags (all colour channels, depth, stencil).
pub const MODE2_CLEAR: u32 = 0xf3;
/// The depth clip control's push header and its word.
pub const DEPTH_CLIP: u32 = 0x0004_1d78;
pub const DEPTH_CLIP_WORD: u32 = 0x004b_8344;
/// The words the tail zeroes, the bytes it sets and the float it zeroes.
pub const TAIL_ZERO: [u32; 3] = [0x0040_75e0, 0x004b_6280, 0x004b_6284];
pub const TAIL_SET: [u32; 2] = [0x004b_6290, 0x004b_6291];
pub const TAIL_FLOAT: u32 = 0x004b_893c;

const ONE: u32 = 0x0045_dbc0;
const ROW_SCALE: u32 = 0x0045_dd40;

/// The words of guest stack below the call the cut stages viewports in.
pub const SCRATCH: u32 = crate::view_setup::SCRATCH;

pub static SCENE_BEGIN: Arm = Arm::new("scene_begin");
pub static RANGE_PUSH: Arm = Arm::new("depth_range_push");

type Cause = &'static str;

fn unread(_: MemFault) -> Cause {
    "unread"
}

fn unwritable(_: MemFault) -> Cause {
    "unwritable"
}

fn float(mem: &dyn GuestMemory, at: u32) -> Result<f32, Cause> {
    mem.f32(at).map_err(unread)
}

/// The body's clamp to `0..max`: below 0 is 0, above `max` is `max`; as
/// `comiss` compares, a NaN passes through.
pub fn clamp(x: f32, max: f32) -> f32 {
    if 0.0 > x {
        0.0
    } else if x > max {
        max
    } else {
        x
    }
}

/// The near and far depth for a record of `mode` and `fraction`, in the
/// body's order of operations (steps 2 and 3).
pub fn range(mem: &dyn GuestMemory, mode: u32, fraction: f32) -> Result<(f32, f32), Cause> {
    let s = float(mem, ROW_SCALE)?;
    let far_in = float(mem, RANGE_FAR_IN)?;
    let k = float(mem, ONE)? / far_in;
    let mut near = clamp(k * float(mem, RANGE_NEAR_IN)? * s, s);
    let mut far = clamp(k * far_in * s, s);
    match mode {
        1 => near = clamp(fraction * k * s, s),
        2 => far = clamp(fraction * k * s, s),
        _ => {}
    }
    Ok((near, far))
}

/// The depth range push `0x00015720` (Code `0x00015720..0x00015776`, its
/// two stack words unread, `ret 8`), also the begin's step 4: the bound
/// viewport ([`Host::bound`]) set again with `[0x00485adc]` and
/// `[0x00485ae0]` as its depth, staged at `scratch`.
pub fn push_range(mem: &mut dyn GuestMemory, host: &dyn Host, scratch: u32) -> Result<(), Cause> {
    let near = mem.u32(RANGE_NEAR).map_err(unread)?;
    let far = mem.u32(RANGE_FAR).map_err(unread)?;
    let bound = host.bound().ok_or("device")?;
    let viewport = [bound[2], bound[3], bound[4], bound[5], near, far];
    let staged: Vec<u8> = viewport.iter().flat_map(|w| w.to_le_bytes()).collect();
    mem.write(scratch, &staged).map_err(unwritable)?;
    if host.viewport(mem, scratch) { Ok(()) } else { Err("device") }
}

/// `0x00013450` with ECX `record`, `esp` its entry.
pub fn begin(mem: &mut dyn GuestMemory, host: &dyn Host, record: u32, esp: u32) -> Result<(), Cause> {
    let scratch = esp.wrapping_sub(SCRATCH);
    let rec = mem.bytes(record, 12).map_err(unread)?;
    mem.write(RECORD, &rec).map_err(unwritable)?;
    let mode = u32::from_le_bytes(rec[4..8].try_into().unwrap());
    let fraction = f32::from_le_bytes(rec[8..12].try_into().unwrap());
    mem.set_u8(COMBINER_BYTE, 0).map_err(unwritable)?;
    let (near, far) = range(&*mem, mode, fraction)?;
    mem.set_u32(RANGE_NEAR, near.to_bits()).map_err(unwritable)?;
    mem.set_u32(RANGE_FAR, far.to_bits()).map_err(unwritable)?;
    if mode == 2 {
        mem.set_u32(TARGET, MODE2_TARGET).map_err(unwritable)?;
        crate::target_bind::bind(mem, host, MODE2_TARGET as i32, 0, true, scratch)?;
        let gate = mem.u8(native_targets::CLEAR_PRELUDE_ON).map_err(unread)? != 0;
        if gate && mem.u32(native_targets::CLEAR_PRELUDE_TARGET).map_err(unread)? == 0 {
            native_targets::prelude(mem, host, scratch)?;
        }
        if !host.clear(mem, MODE2_CLEAR, 0, 1f32.to_bits(), 0) {
            return Err("device");
        }
    }
    push_range(mem, host, scratch)?;
    mem.set_u32(DEPTH_CLIP_WORD, 0).map_err(unwritable)?;
    if !host.simple_state(mem, DEPTH_CLIP, 0) {
        return Err("device");
    }
    for at in TAIL_ZERO {
        mem.set_u32(at, 0).map_err(unwritable)?;
    }
    for at in TAIL_SET {
        mem.set_u8(at, 1).map_err(unwritable)?;
    }
    mem.set_u32(TAIL_FLOAT, 0).map_err(unwritable)?;
    Ok(())
}

fn begin_call(cpu: &mut runtime::CpuAbi, ctx: &mut runtime::ExecCtx, _addr: u32) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    SCENE_BEGIN.call();
    let host = native_targets::installed("scene_begin");
    let rt = Arc::clone(ctx.runtime());
    {
        let mut mem = rt.memory();
        begin(&mut *mem, &*host, cpu.ecx, cpu.esp).unwrap_or_else(|cause| unhandled("scene_begin", cause));
    }
    cpu.eax = cpu.eax & !0xff | 1;
    ctx.memory().ret(cpu, 0)
}

fn push_call(cpu: &mut runtime::CpuAbi, ctx: &mut runtime::ExecCtx, _addr: u32) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    RANGE_PUSH.call();
    let host = native_targets::installed("depth_range_push");
    let rt = Arc::clone(ctx.runtime());
    {
        let mut mem = rt.memory();
        push_range(&mut *mem, &*host, cpu.esp.wrapping_sub(SCRATCH)).unwrap_or_else(|cause| unhandled("depth_range_push", cause));
    }
    ctx.memory().ret(cpu, 8)
}

/// The counters `render.scene` reports.
pub fn counters() -> Vec<(String, u64)> {
    SCENE_BEGIN.counters().into_iter().chain(RANGE_PUSH.counters()).collect()
}

/// Places the begin's and the range push's implementations
/// (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    b.raw().implement(&guest_layout::points::RENDER_SCENE_BEGIN, "native_scene_begin", begin_call).context_only();
    b.raw().implement(&guest_layout::points::DEPTH_RANGE_PUSH, "native_depth_range_push", push_call).context_only();
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use guest_layout::memory::FlatMemory;

    use super::*;
    use crate::native_targets::Bind;

    #[derive(Default)]
    struct Device {
        clears: Mutex<Vec<[u32; 4]>>,
        viewports: Mutex<Vec<[u32; 6]>>,
        states: Mutex<Vec<(u32, u32)>>,
        held: Mutex<[u32; 8]>,
    }

    impl Host for Device {
        fn bind(&self, _: &mut dyn GuestMemory, _: Bind, colour: u32, depth: u32) -> bool {
            let mut h = self.held.lock().unwrap();
            h[0] = colour;
            h[1] = depth;
            true
        }
        fn clear(&self, _: &mut dyn GuestMemory, flags: u32, colour: u32, z: u32, stencil: u32) -> bool {
            self.clears.lock().unwrap().push([flags, colour, z, stencil]);
            true
        }
        fn bound(&self) -> Option<[u32; 8]> {
            Some(*self.held.lock().unwrap())
        }
        fn simple_state(&self, _: &mut dyn GuestMemory, header: u32, value: u32) -> bool {
            self.states.lock().unwrap().push((header, value));
            true
        }
        fn viewport(&self, mem: &mut dyn GuestMemory, at: u32) -> bool {
            let v: [u32; 6] = std::array::from_fn(|i| mem.u32(at + 4 * i as u32).unwrap());
            self.held.lock().unwrap()[2..].copy_from_slice(&v);
            self.viewports.lock().unwrap().push(v);
            true
        }
    }

    const REC: u32 = 0x0060_0000;
    const ESP: u32 = 0x0060_8000;

    fn mem(mode: u32, fraction: f32) -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u32(ONE, 1f32.to_bits()).unwrap();
        m.set_u32(ROW_SCALE, 1f32.to_bits()).unwrap();
        m.set_u32(RANGE_NEAR_IN, 0.25f32.to_bits()).unwrap();
        m.set_u32(RANGE_FAR_IN, 0.5f32.to_bits()).unwrap();
        m.write(REC, &[7u32.to_le_bytes(), mode.to_le_bytes(), fraction.to_bits().to_le_bytes()].concat()).unwrap();
        m.set_u8(COMBINER_BYTE, 1).unwrap();
        m.set_u32(DEPTH_CLIP_WORD, 5).unwrap();
        m.set_u32(TAIL_FLOAT, 1f32.to_bits()).unwrap();
        m
    }

    fn device() -> Device {
        let d = Device::default();
        *d.held.lock().unwrap() = [0x10, 0x20, 0, 0, 640, 480, 0, 1f32.to_bits()];
        d
    }

    #[test]
    fn mode_0_sets_the_range_on_the_bound_viewport_and_clears_nothing() {
        let (mut m, d) = (mem(0, 0.9), device());
        begin(&mut m, &d, REC, ESP).unwrap();
        assert_eq!(m.bytes(RECORD, 12).unwrap(), m.bytes(REC, 12).unwrap());
        assert_eq!(m.u8(COMBINER_BYTE).unwrap(), 0);
        // k = 2: near 0.25 * 2, far 0.5 * 2.
        assert_eq!(m.f32(RANGE_NEAR).unwrap(), 0.5);
        assert_eq!(m.f32(RANGE_FAR).unwrap(), 1.0);
        assert_eq!(*d.viewports.lock().unwrap(), vec![[0, 0, 640, 480, 0.5f32.to_bits(), 1f32.to_bits()]]);
        assert!(d.clears.lock().unwrap().is_empty());
        assert_eq!(*d.states.lock().unwrap(), vec![(DEPTH_CLIP, 0)]);
        assert_eq!(m.u32(DEPTH_CLIP_WORD).unwrap(), 0);
        assert_eq!((m.u8(TAIL_SET[0]).unwrap(), m.u8(TAIL_SET[1]).unwrap()), (1, 1));
        assert_eq!(m.u32(TAIL_FLOAT).unwrap(), 0);
    }

    #[test]
    fn mode_1_takes_the_fraction_as_the_near_clamped() {
        let (mut m, d) = (mem(1, 0.9), device());
        begin(&mut m, &d, REC, ESP).unwrap();
        // 0.9 * 2 clamps to the scale 1.0.
        assert_eq!(m.f32(RANGE_NEAR).unwrap(), 1.0);
        assert_eq!(m.f32(RANGE_FAR).unwrap(), 1.0);
        assert_eq!(clamp(-1.0, 1.0), 0.0);
        assert!(clamp(f32::NAN, 1.0).is_nan());
    }

    #[test]
    fn mode_2_binds_target_0x12_and_clears_it() {
        let (mut m, d) = (mem(2, 0.2), device());
        // Target 0x12's record: a texture, on, one level.
        let r = native_targets::TARGETS + native_targets::TARGET_STRIDE * MODE2_TARGET;
        m.set_u32(r + 0x88, 1).unwrap();
        m.set_u32(r + 0x78, 1).unwrap();
        m.set_u32(crate::target_bind::DEVICE_DEPTH, 0x99).unwrap();
        begin(&mut m, &d, REC, ESP).unwrap();
        assert_eq!(m.u32(TARGET).unwrap(), MODE2_TARGET);
        assert_eq!(m.f32(RANGE_FAR).unwrap(), 0.4);
        let held = *d.held.lock().unwrap();
        assert_eq!((held[0], held[1]), (r + 0x18, 0x99));
        assert_eq!(*d.clears.lock().unwrap(), vec![[MODE2_CLEAR, 0, 1f32.to_bits(), 0]]);
        let last = *d.viewports.lock().unwrap().last().unwrap();
        assert_eq!(&last[4..], &[0.5f32.to_bits(), 0.4f32.to_bits()]);
    }

    #[test]
    fn the_range_push_sets_the_globals_range_on_the_bound_viewport() {
        let (mut m, d) = (mem(0, 0.0), device());
        m.set_u32(RANGE_NEAR, 0.125f32.to_bits()).unwrap();
        m.set_u32(RANGE_FAR, 0.75f32.to_bits()).unwrap();
        push_range(&mut m, &d, ESP - SCRATCH).unwrap();
        assert_eq!(*d.viewports.lock().unwrap(), vec![[0, 0, 640, 480, 0.125f32.to_bits(), 0.75f32.to_bits()]]);
    }
}
