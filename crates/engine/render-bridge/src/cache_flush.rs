//! The resource caches' flushes and an owner's unload in Rust
//! (`engine::native_cache_flush`), with no push-buffer kick, and the
//! blocking allocations' wait with no fence peek. Every run, on every host
//! (the native boot and the browser's plan): retail's flush and wait read
//! the D3D device `[0x00407488]`, which no one makes, so the lifted bodies
//! fault at `0x0012d0cf`. Each body owns its entry and its return sites; a
//! transfer anywhere else is the original's by construction (a site the
//! body does not own). The layer end finishes its own calls with atomic
//! continuations; other cache bodies keep their registered image resumes.

use engine::native_cache_flush::{LAYER_END_CALLS, TABLE};
use engine::sim_objects::Body;
use guest_layout::points;
use guest_layout::points::cache_wait::WAITS;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi, abi};

/// The feature's id.
pub const ID: &str = "cache-flush";
/// The label the bodies install under.
pub const LABEL: &str = "cache flush";
/// The label the allocations' wait installs under.
pub const WAIT_LABEL: &str = "cache wait";

/// The flushes, the owner's unload and the allocations' wait.
pub struct CacheFlush;

impl Feature for CacheFlush {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The resource caches' flushes and waits, with no device")
            .always_on()
            .doc("docs/graphics/d3d-nv2a.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The caches are guest game state, saved with it.
        b.snapshot(SnapshotPolicy::Stateless);
        install(b);
        Ok(())
    }
}

fn install(b: &mut Builder) {
    b.calls_guest_slice(LAYER_END_CALLS);
    for &body in TABLE.bodies() {
        let point = body.point;
        if point.base == points::LAYER_END.base {
            b.raw()
                .implement(point, LABEL, move |cpu, ctx, pc| {
                    assert_eq!(pc, point.base, "{}: non-entry dispatch", point.name);
                    layer_end(body, cpu, ctx, pc)
                })
                .context_only()
                .replaces_guest();
            continue;
        }
        b.raw()
            .implement(point, LABEL, move |cpu, ctx, pc| {
                let site = pc != point.base && body.sites.contains(&pc);
                if pc != point.base && !site {
                    return original(cpu, ctx, pc);
                }
                let mut mem = ctx.memory();
                body.segment(cpu, &mut mem, pc)
            })
            .resumes(body.sites)
            .context_only();
    }
    // The blocking allocations' wait: the GPU kick and the fence peek are
    // gone; the yield stays (`guest_layout::points::cache_wait`).
    for wait in &WAITS {
        b.raw()
            .before(&wait.site, WAIT_LABEL, move |_| {
                std::thread::yield_now();
                Ok(Flow::Return(TransferAbi::resume(wait.resume)))
            })
            .context_only();
    }
}

/// The segment pushes its retail return address. Replace that stack word
/// with a runner token, preserving arguments and callee stack cleanup.
fn layer_end(body: &'static Body, cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        body.segment(cpu, &mut mem, pc)?
    };
    assert_ne!(transfer.route, abi::RESUME, "LAYER_END: generated resume");
    if transfer.kind != abi::CALL {
        return Ok(transfer);
    }
    let site = transfer.resume_pc;
    let origin = match site {
        0x445f7 => "LAYER_END depth input at 0x445f7",
        0x445fd => "LAYER_END stipple restore at 0x445fd",
        0x44647 => "LAYER_END mode 10 reset at 0x44647",
        0x4464e => "LAYER_END mode 11 reset at 0x4464e",
        _ => panic!("LAYER_END: unknown return site {site:#x}"),
    };
    let rt = ctx.runtime().clone();
    let stack = cpu.esp;
    cpu.esp = stack.wrapping_add(4);
    // The short render-state callbacks and their return links finish in the
    // same slice so a snapshot never finds a live Rust continuation here.
    let result = ctx.call_guest_atomic(cpu, &mut rt.memory(), transfer.target_pc, origin, move |cpu, ctx| {
        cpu.eip = site;
        layer_end(body, cpu, ctx, site)
    });
    cpu.esp = stack;
    result
}

/// The original at a pc inside the body that is neither its entry nor one
/// of its sites.
fn original(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let handler = ctx.runtime().resolve_original(pc).ok_or(GuestFault {
        addr: pc,
        len: 1,
        access: runtime::guest::Access::Execute,
        reason: runtime::guest::FaultReason::Unmapped,
    })?;
    Ok(handler.invoke(cpu, ctx, pc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hooks::{Base, Registry, Switches};
    use runtime::{Dispatch, Guest, Runner, Runtime, guest::Permissions};
    use std::sync::{Arc, Mutex};

    #[test]
    fn every_flush_installs_with_its_sites() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&CacheFlush).unwrap();
        let plan = registry.build(&Base).unwrap();
        for body in TABLE.bodies() {
            let implement = plan.chains[&body.point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, LABEL, "{}", body.point.name);
            if body.point.base == points::LAYER_END.base {
                assert!(implement.replaces_guest());
                assert_eq!(implement.continuation_sites(), (&[][..], &[][..]));
                assert!(plan.replaced(&[body.point.base].into_iter().collect()).contains_key(&body.point.base));
                for target in LAYER_END_CALLS {
                    assert!(plan.calls_guest.contains_key(target), "missing callout {target:#x}");
                }
            } else {
                assert_eq!(implement.continuation_sites().0, body.sites, "{}", body.point.name);
            }
        }
    }

    #[test]
    fn layer_end_callouts_return_to_rust_with_the_retail_stack() {
        const STACK: u32 = 0x0010_0100;
        const CALLER: u32 = 0x0030_0000;
        for (layer, reset) in [(10, 0x0004_96a0), (11, 0x0004_9740)] {
            let mut guest = Guest::new();
            for (addr, len) in [(0x0010_0000, 0x1000), (0x0045_d000, 0x1000),
                (0x004b_8000, 0x1000), (0x0046_7000, 0x1000), (0x0048_5000, 0x1000)] {
                guest.map_zeroed(addr, len, Permissions::RW).unwrap();
            }
            for addr in [0x0001_c000, 0x0004_9000, 0x003f_8000, CALLER] {
                guest.map_zeroed(addr, 0x1000, Permissions::RX).unwrap();
            }
            guest.set_u32(STACK, CALLER).unwrap();
            guest.set_u32(0x0045_dbc0, 1.0f32.to_bits()).unwrap();
            guest.set_u32(0x0045_dbdc, 0.001f32.to_bits()).unwrap();
            guest.set_u32(0x004b_8494, 0.5f32.to_bits()).unwrap();
            guest.set_u32(0x0046_7130, layer).unwrap();
            guest.set_u32(0x0048_58b4, 9).unwrap();
            let calls = Arc::new(Mutex::new(Vec::new()));
            let mut dispatch = Dispatch::default();
            for &target in LAYER_END_CALLS {
                let calls = calls.clone();
                dispatch.register_generated_rust(target, move |cpu, ctx, _| {
                    calls.lock().unwrap().push(target);
                    let mem = ctx.memory();
                    if target == 0x0001_c290 {
                        assert_eq!(f32::from_le_bytes(cpu.xmm[0][..4].try_into().unwrap()), 1.0);
                        cpu.eax = 0x55;
                    }
                    if target == 0x003f_8cc0 {
                        assert_eq!(mem.u32(cpu.esp + 4)?, 0x55);
                    }
                    mem.ret(cpu, if target == 0x003f_8cc0 { 4 } else { 0 })
                }).unwrap();
            }
            dispatch.register_generated_rust(CALLER, |_, _, _| Ok(TransferAbi::stop(0))).unwrap();
            let mut ctx = ExecCtx::new(Runtime::new(guest, dispatch), 1);
            let mut cpu = CpuAbi { esp: STACK, ..CpuAbi::default() };
            let body = TABLE.bodies().iter().copied().find(|b| b.point.base == points::LAYER_END.base).unwrap();
            let transfer = layer_end(body, &mut cpu, &mut ctx, body.point.base).unwrap();
            assert_eq!(Runner::default().run_from(&mut cpu, &mut ctx, transfer), TransferAbi::stop(0));
            assert_eq!(*calls.lock().unwrap(), [0x0001_c290, 0x003f_8cc0, reset]);
            assert_eq!(cpu.esp, STACK + 4);
            assert_eq!(ctx.memory().u32(0x0046_7130).unwrap(), 0);
            assert_eq!(ctx.memory().u32(0x0048_58b4).unwrap(), u32::MAX);
            assert_eq!(ctx.memory().u32(0x004b_8494).unwrap(), 1.0f32.to_bits());
            assert!(ctx.live_continuations().is_empty());
        }
    }
}
