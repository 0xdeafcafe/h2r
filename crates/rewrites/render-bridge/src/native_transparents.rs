//! Submit each sorted geometry part to the resident layer-15 draw at its
//! dispatch position.

use std::sync::Arc;

use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Manifest};

pub mod sort;

pub const ID: &str = "native-transparents";

pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub struct NativeTransparents;

impl Feature for NativeTransparents {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Ordered native draws for sorted transparents").always_on()
            .doc("docs/rewrites/native-render/world/native-transparents.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The guest's handler never runs: a refusal is a gap and the entry
        // draws nothing.
        b.raw()
            .implement(&points::TRANSPARENT_GEOMETRY, "native_transparents_entry", |cpu, ctx, _| {
                let rt = Arc::clone(ctx.runtime());
                if let Err(cause) = crate::effects_shadow::geometry::answer_handler(&mut *rt.memory(), cpu.esp) {
                    crate::gap::once(format_args!("sorted transparent geometry: {cause}"));
                }
                ctx.memory().ret(cpu, 4)
            })
            .context_only()
            .optional()
            .replaces_guest();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
