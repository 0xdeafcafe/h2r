//! The native shadows' switch, on with the native
//! renderer (`impl.render.native`, on by default). The object shadows
//! (`0x000335e0`) are a cut (`crate::cut`): their layers draw from the scene
//! in [`SLOT`], before layer 7, at any render scale.

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-shadows";

/// The view slot the object shadows draw in: slot 3, then layer 7.
pub const SLOT: frame_scene::ViewSlot = frame_scene::ViewSlot::ShadowsAndLayer7;

pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub struct NativeShadows;

impl Feature for NativeShadows {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Native shadow-map production and comparison").always_on()
            .doc("docs/rewrites/native-render/lighting/native-shadows.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
