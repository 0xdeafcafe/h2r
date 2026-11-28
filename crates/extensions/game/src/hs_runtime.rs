//! The HaloScript runtime on the running game: map initialisation
//! (`0x002090a0`) runs in the Rust VM, so the guest never creates a script
//! thread (docs/engine/hs_vm.md, "Guest adapter"; `engine::hs_runtime`).
//! The per-tick update is the tick driver's phase 8 (`engine::hs_update`).

use guest_layout::entry::Ret;
use hooks::{BuildError, Builder, Manifest, SnapshotPolicy, points};

/// The stack the entry keeps below itself for the guest calls it makes.
const RESERVE: u32 = 0x100;

pub struct HsRuntime;

impl hooks::Feature for HsRuntime {
    fn manifest(&self) -> Manifest {
        Manifest::new("hs-runtime", "HaloScript map initialisation in the Rust VM")
            .doc("docs/engine/hs_vm.md")
    }

    fn build(&self, b: &mut Builder<'_>) -> Result<(), BuildError> {
        b.raw().implement_async(&points::HS_NEW_MAP, "initialise the script VM", |cx| {
            Box::pin(async move {
                engine::hs_runtime::initialize(&cx, RESERVE).await?;
                Ok(Ret::new(0, 0))
            })
        });
        // The VM's threads and cells live outside guest RAM: a machine
        // snapshot carries them as a section and a load rebuilds the VM on
        // the restored map's tables.
        b.snapshot(SnapshotPolicy::section(engine::hs_runtime::save, |bytes, rt| {
            engine::hs_runtime::restore(&*rt.memory(), bytes)
        }));
        Ok(())
    }
}
