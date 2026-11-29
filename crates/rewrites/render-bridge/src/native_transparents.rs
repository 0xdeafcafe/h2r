//! Submit each sorted geometry part to the resident layer-15 draw at its
//! dispatch position.

use std::sync::Arc;

use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Flow, Manifest};

pub mod sort;

pub const ID: &str = "native-transparents";

pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub struct NativeTransparents;

impl Feature for NativeTransparents {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Ordered native draws for sorted transparents")
            .doc("docs/graphics/native-transparents.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.raw()
            .before(&points::TRANSPARENT_GEOMETRY, "native_transparents_entry", |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let result = crate::effects_shadow::geometry::answer_handler(&mut *rt.memory(), c.cpu.esp);
                match result {
                    Ok(true) => c.ret(4).map(Flow::Return),
                    Ok(false) => Ok(Flow::Continue),
                    // A gap: logged once, the geometry draws as nothing.
                    Err(cause) => {
                        crate::gap::once(format_args!("sorted transparent geometry: {cause}"));
                        c.ret(4).map(Flow::Return)
                    }
                }
            })
            .context_only()
            .optional();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
