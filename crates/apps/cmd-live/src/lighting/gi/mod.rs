//! Studio's offline baker. Both commands take a custom map served by
//! the native loader. The GPU bench and mesh inspections are independent.
pub(super) mod bake;
pub(super) mod disc;
pub(super) mod level_bake;
pub(super) mod lightmaps;
pub(super) mod rays;
pub(super) mod receivers_mesh;

pub(super) use light_bake::*;
