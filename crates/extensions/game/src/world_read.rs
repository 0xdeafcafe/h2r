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

impl native_render::camera::GuestRead for ReadMemory<'_> {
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

/// The active structure BSP's index in the scenario's BSP block: the
/// game globals' (`guest_layout::points::GAME_GLOBALS`) `i16` at `+2`, as
/// `0x0011c1b0` and `0x00137d40` index the block with it
/// (`live_telemetry::layout::GLOBALS_ACTIVE_BSP`). `None` when negative
/// or unread.
pub fn active_bsp_index(mem: &dyn GuestMemory) -> Option<u16> {
    let globals = mem.u32(guest_layout::points::GAME_GLOBALS.base).ok().filter(|&g| g != 0)?;
    u16::try_from(mem.u16(globals + 2).ok()? as i16).ok()
}
