//! The resource caches' flushes and an owner's unload in Rust
//! (`engine::native_cache_flush`), with no push-buffer kick, and the
//! blocking allocations' wait with no fence peek. Every run, on every host
//! (the native boot and the browser's plan): retail's flush and wait read
//! the D3D device `[0x00407488]`, which no one makes, so the lifted bodies
//! fault at `0x0012d0cf`. Each body owns its entry and its return sites; a
//! transfer anywhere else is the original's by construction (a site the
//! body does not own).

use engine::native_cache_flush::TABLE;
use guest_layout::points::cache_wait::WAITS;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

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
    for &body in TABLE.bodies() {
        let point = body.point;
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

    #[test]
    fn every_flush_installs_with_its_sites() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&CacheFlush).unwrap();
        let plan = registry.build(&Base).unwrap();
        for body in TABLE.bodies() {
            let implement = plan.chains[&body.point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, LABEL, "{}", body.point.name);
            assert_eq!(implement.continuation_sites().0, body.sites, "{}", body.point.name);
        }
    }
}
