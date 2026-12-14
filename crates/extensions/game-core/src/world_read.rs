//! What the models and the Theater host view read of a map's resources and
//! guest memory without naming the render glue
//! (docs/dev/crate-structure.md, "The `game` split"): raw resource reads
//! over the map and its shared maps, a read-only view of the guest's memory,
//! the active BSP's index and the image decode. `native_world_glue` re-exports them at its old path.

use guest_layout::memory::GuestMemory;

/// The decodes live in the renderer, where the editor and Theater's host
/// view share them.
pub use native_render::load::decode_image;

/// The hook's guest memory, read-only.
pub struct ReadMemory<'a>(pub &'a dyn GuestMemory);

impl scene_extract::GuestRead for ReadMemory<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> { self.0.u32(addr).ok() }
}

/// Raw resource reads over the map and its shared maps.
pub struct Raw(pub assets::ResourceFiles);

impl tags::geometry::RawSource for Raw {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0
            .read(pointer.file, pointer.offset, size)
            .map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

// Match the identity used to decide whether a BSP switch needs a load.
pub use render_bridge::native_map_work::active_bsp_index;
