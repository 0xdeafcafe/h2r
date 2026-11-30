//! The gather's setup arm (docs/rewrites/native-render/world/native-visibility.md, "The
//! gather's setup"): `engine::visibility_setup`'s byte arm, reset here at
//! a map load or a snapshot restore. No guest hook stands at `0x00132b80`.

use engine::visibility_setup::arm;

/// A map load or a snapshot restore: the arm learns again.
pub(crate) fn new_map() {
    arm::new_map();
}
