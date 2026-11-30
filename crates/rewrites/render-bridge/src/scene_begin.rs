//! The depth range push `0x00015720` in Rust (docs/rewrites/engine/render-loop.md,
//! "One frame"): the bound viewport set again with the depth range
//! `[0x00485adc]`, `[0x00485ae0]` ([`push_range`]), for its callers outside
//! the cut frame (`0x00254200`, `0x0004a780`). The scene passes' begin
//! `0x00013450` that also made it is cut with the guest render loop
//! (`crate::one_frame`).
//!
//! No guest body runs. A push this cannot make panics, named
//! `depth_range_push: <cause>` (`host`, `unread`, `unwritable`, `device`).
//! Counted `depth_range_push_calls`.

use std::sync::Arc;

use guest_layout::memory::{GuestMemory, MemFault};

use crate::native_targets::{self, unhandled, Arm, Host};

/// The depth range the push sets.
pub const RANGE_NEAR: u32 = 0x0048_5adc;
pub const RANGE_FAR: u32 = 0x0048_5ae0;
/// The depth clip control's push header.
pub const DEPTH_CLIP: u32 = 0x0004_1d78;

/// The words of guest stack below the call the cut stages viewports in.
pub const SCRATCH: u32 = crate::view_setup::SCRATCH;

pub static RANGE_PUSH: Arm = Arm::new("depth_range_push");

type Cause = &'static str;

fn unread(_: MemFault) -> Cause {
    "unread"
}

fn unwritable(_: MemFault) -> Cause {
    "unwritable"
}

/// The depth range push `0x00015720` (Code `0x00015720..0x00015776`, its
/// two stack words unread, `ret 8`): the bound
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
    RANGE_PUSH.counters()
}

/// Places the range push's implementation (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    b.raw().implement(&guest_layout::points::DEPTH_RANGE_PUSH, "native_depth_range_push", push_call).context_only().replaces_guest();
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

    const ESP: u32 = 0x0060_8000;

    fn device() -> Device {
        let d = Device::default();
        *d.held.lock().unwrap() = [0x10, 0x20, 0, 0, 640, 480, 0, 1f32.to_bits()];
        d
    }

    #[test]
    fn the_range_push_sets_the_globals_range_on_the_bound_viewport() {
        let (mut m, d) = (FlatMemory::new(0x0040_0000, 0x0030_0000), device());
        m.set_u32(RANGE_NEAR, 0.125f32.to_bits()).unwrap();
        m.set_u32(RANGE_FAR, 0.75f32.to_bits()).unwrap();
        push_range(&mut m, &d, ESP - SCRATCH).unwrap();
        assert_eq!(*d.viewports.lock().unwrap(), vec![[0, 0, 640, 480, 0.125f32.to_bits(), 0.75f32.to_bits()]]);
    }
}
