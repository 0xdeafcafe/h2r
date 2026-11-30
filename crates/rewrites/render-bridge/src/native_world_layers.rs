//! Layer context the native renderer pairs with the guest's opaque layer draws.

use std::cell::Cell;

use guest_layout::points;
use native_render::world_layers::{Site, Texaccum};

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-world-layers";

pub fn on(_: &hooks::Switches) -> bool {
    true
}

#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub number: u32,
    pub view: u32,
    pub caller_return: u32,
    pub site: Site,
    pub list: u32,
    pub stencil_off: bool,
    pub texaccum: Option<Texaccum>,
}

thread_local! {
    static LAYER: Cell<Option<Layer>> = const { Cell::new(None) };
}

pub fn current() -> Option<Layer> {
    LAYER.get()
}

pub struct NativeWorldLayers;

impl Feature for NativeWorldLayers {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "World and object opaque layers").always_on().doc("docs/rewrites/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        b.raw()
            .observe_before(&points::LAYER_END, "native_world_layers_end", |_| {
                LAYER.set(None)
            })
            .context_only();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
