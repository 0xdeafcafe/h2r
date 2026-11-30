//! The equipment's kernels under the kinds' namespace
//! (docs/rewrites/sim-world/sim-world-design.md, "Stores"). Equipment has no update of
//! its own: its slot `+40` is the item level `10b4d0` it shares with
//! weapons and garbage (docs/rewrites/sim-objects/object-update.md), so the kernel is
//! [`crate::item::update`] over [`ItemHost`], which
//! `sim_bridge::sim_item` hosts live for the equipment, weapon and garbage
//! descriptors alike. The modules stay where they are; this is the name the
//! `World` rows use.

pub use crate::item::{Constants, Definition, ItemHost, update};
