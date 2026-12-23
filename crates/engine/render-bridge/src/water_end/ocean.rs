//! The BSP ocean of the water end (Code, `0x0003c3ff..0x0003c632`;
//! docs/engine/render-bridge/display.md, "The water end"), in Rust.
//!
//! [`run`] makes the body's steps in the guest's order, calls no guest
//! helper, and returns what the body leaves in EAX and ECX:
//!
//! | Step | Made |
//! |---|---|
//! | grid `0x0003ca90` | Rust ([`engine::ocean_grid`]), its aspect widened to [`grid_lens`] |
//! | gate `0x0003c270`, the ocean's occlusion query | [`Device::visible`]: Rust over the native flare query's count pass ([`gate`]) |
//! | gate `0x0012de70`, the geometry block's residency | Rust ([`cache::resident`]); an empty block goes to the stamps; one the guest's cache has not loaded draws, as retail's does once its blocking load (`0x0012dfba`, `0x0012e038..0x0012e047`) returns |
//! | the shader `[definition + 4]` to its implementation's flags `+0x118`, an `MTRP` or `3trp`'s template through its group's object (`0x00137bd0`) | Rust ([`shader`], [`template_block`]) |
//! | copy `0x0003bea0` (bit 20) | Rust ([`first_copy`]): the frame's first call restores the open shader, copies the bound colour into `Game(0x16)` through [`Host::copy_view`](crate::native_targets::Host::copy_view) and sets the frame's flags |
//! | pass `0x00131ed0`, `0x0003bd00` (bit 19) | Rust ([`reflection::pass`]): the sky drawn into `Game(0x15)` from the camera mirrored about the water's height |
//! | alpha clear `0x0003c515` | `native_targets::cut_clear(0x10, 0x00ffffff, 0, 0)` on the bound target |
//! | the draw state, the zeroed lighting `0x004c1a90`, shader begin `0x0001bbf0`, quads `0x0001c8a0(8, [geometry + 0x20], [geometry + 0x24])` | [`Device::draw`]: the native ocean program from the map over the frame's record ([`Draw`], `frame_scene::late::Ocean`), its registers `native_render::ocean_gpu::uniforms`; the quads and stream are the definition's section read from the map at the load (`native_render::load::OceanGeometry`), not the guest's copy |
//! | stamps `0x0003bcb0` | Rust per image ([`stamp_images`], [`cache::stamp`]) |
//!
//! No device state of the draw is written: the stream record
//! `0x0051f0f0`, the block at `0x004c1a90`, the shader cache
//! `0x00485b48` and the stage caches keep what the draw before left.
//!
//! What the stage cannot make is a cause, `unimplemented!("water ocean:
//! <cause>")`, or for the copies `unimplemented!("water ocean copy:
//! <cause>")` (`copy_cache`, `copy_restore`, `copy_target`, and the
//! reflection's, [`reflection`]):
//! `unread`, `unwritable`, `host`, `clear`,
//! `structure` (the upload's float model refused), `view` (no keyed
//! view to file the ocean in), `world` (the native world not loaded),
//! `program` (the load made no ocean pass or geometry), `stream` (the
//! grid's vertices do not match the program), `target` (a
//! sampled target not made or aliased), `draw` (the native draw refused),
//! `flare_host`, `placed` (the gate's count pass not placed). An image
//! the texture cache does not hold yet is left unstamped ([`cache`]). The
//! grid's are
//! `unimplemented!("water ocean grid: <cause>")`: `unread`, `unwritable`,
//! `simd` (an unmasked SSE exception), `x87` (an unmasked x87 exception
//! or an operation the model stops on).

use std::sync::atomic::{AtomicU32, Ordering};

use engine::light_constants::Error as FloatError;
use engine::ocean_grid;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, entry_layout};
use guest_layout::{TagEntry, View};
use sim_tags::generated::layout::{
    Bitm, BitmImages, PRTM, Prt3, Shad, ShadPostprocess, ShadPostprocessBitmaps, Spas, SpasPostprocess,
    SpasPostprocessImplementations, Stem, StemPostprocess, StemPostprocessLayers, StemPostprocessLods,
    StemPostprocessPasses,
};
use tags::shader::{IndexRange, OCEAN_LAYER};

use super::{BSP, WATER_COUNT};
use crate::native_targets::Host;

pub mod cache;
pub mod gate;
pub mod reflection;
#[cfg(test)]
mod fake;

/// A step the stage cannot make.
pub type Cause = &'static str;

/// The tag table's pointer: entries of 16 bytes, the group at `+0`, the
/// data at `+8`.
pub const TAGS: u32 = TAG_ENTRIES_GLOBAL;
/// The groups whose template is a virtual call (`0x00137bd0`, `[vtable +
/// 0x28]`), and the static objects it picks for them (vtables
/// `0x004535f0` and `0x00453598`).
pub const GROUP_MTRP: u32 = u32::from_be_bytes(tags::shader::PRTM.0);
pub const GROUP_3TRP: u32 = u32::from_be_bytes(tags::shader::PRT3.0);
pub const OBJECT_3TRP: u32 = 0x0047_9868;
pub const OBJECT_MTRP: u32 = 0x0047_9874;
/// The definition's words: its shader and its geometry block info (the
/// block `0x0012de70` loads).
pub const SHADER: u32 = 4;
pub const GEOMETRY_BLOCK: u32 = 0x10;
/// The frame's structure target copy flag (`0x0003bea0` sets it; the frame
/// step clears it) and the game target the copy is made into.
pub const TARGET_COPIED: u32 = 0x0050_9430;
pub const COPY_INTO: u32 = 0x16;
/// The implementation flags' copy bits.
pub const COPY_BIT: u32 = 20;
pub const PASS_BIT: u32 = 19;

/// What the body leaves at its return: `mov al, 1` over EAX, and ECX.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub eax: u32,
    pub ecx: u32,
}

/// One ocean draw: the frame's record. Its quads and stream are the
/// definition's section, which the host reads from the map
/// ([`crate::water_end::OceanHost::quads`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draw {
    pub ocean: frame_scene::late::Ocean,
}

/// The device side: boot's glue in a game, a recorder in the tests.
pub trait Device {
    /// The device calls of the clear and the copy.
    fn host(&self) -> &dyn Host;
    /// 64 bytes of guest stack the clear stages its words in.
    fn scratch(&self) -> u32;
    /// The ocean's pass from the map over `draw`, on the bound target.
    fn draw(&mut self, mem: &mut dyn GuestMemory, draw: &Draw) -> Result<(), Cause>;
    /// The gate `0x0003c270(definition)`: whether the ocean is seen
    /// ([`gate::visible`] over the native flare query).
    fn visible(&mut self, mem: &mut dyn GuestMemory, definition: u32) -> Result<bool, Cause>;
    /// The sky `0x0003ede0` on the bound target under the view the
    /// reflection made, whose `c[0..12]` are `constants`
    /// ([`reflection::pass`]).
    fn sky(&mut self, mem: &mut dyn GuestMemory, constants: &[u32; 48]) -> Result<(), Cause>;
    /// The ocean's mirror for the view the reflection made (`constants` as
    /// for [`Device::sky`]) over the water plane at `height`: the frame's
    /// opaque world and objects drawn again on the bound target before the
    /// sky when Reflections is Planar ([`reflection::pass`]).
    fn mirror(&mut self, _mem: &mut dyn GuestMemory, _constants: &[u32; 48], _height: f32) -> Result<(), Cause> {
        Ok(())
    }
    /// The caller's MXCSR, which the grid's sticky flags land in, and its
    /// x87 control word.
    fn fp(&mut self) -> (&mut u32, u16);
    /// The displayed lens's factor the grid's aspect widens by.
    fn lens(&self) -> f32 {
        grid_lens()
    }
}

/// The displayed lens's factor, as f32 bits: 1 (the retail grid) until
/// render-aspect sets its view lens.
static GRID_LENS: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Sets the factor the grid's aspect widens by
/// ([`ocean_grid::widen_aspect`]): render-aspect's view lens, the
/// fitted guest camera's or the device's per-draw lens.
pub fn set_grid_lens(factor: f32) {
    GRID_LENS.store(factor.to_bits(), Ordering::Relaxed);
}

pub fn grid_lens() -> f32 {
    f32::from_bits(GRID_LENS.load(Ordering::Relaxed))
}

/// The grid's cause.
fn grid_cause(e: FloatError) -> Cause {
    match e {
        FloatError::Memory(MemFault { write: true, .. }) => "unwritable",
        FloatError::Memory(_) => "unread",
        FloatError::Simd => "simd",
        FloatError::X87(_) => "x87",
        _ => "other",
    }
}

/// A grid the native renderer cannot make is a gap (logged once, the ocean
/// not drawn); a memory fault stays a stop.
fn grid_unported(cause: Cause) -> ! {
    if cause.starts_with("unread") || cause.starts_with("unwritable") {
        unimplemented!("water ocean grid: {cause}")
    }
    crate::gap::raise(format_args!("water ocean grid: {cause}"))
}

/// The shader's words the body reads (`0x0003c439..0x0003c4d6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shader {
    /// `[definition + 4]`, the shader's tag index.
    pub index: u32,
    /// The implementation's `+0x100`, left in EDI.
    pub word: u32,
    /// The implementation's flags `+0x118`.
    pub flags: u32,
    /// ESI, ECX and EDX as the lookup leaves them.
    pub esi: u32,
    pub ecx: u32,
    pub edx: u32,
}

impl Shader {
    pub fn copies(&self) -> bool {
        (self.flags >> COPY_BIT) & 1 != 0
    }
    pub fn passes(&self) -> bool {
        (self.flags >> PASS_BIT) & 1 != 0
    }
}

fn unread(_: MemFault) -> Cause {
    "unread"
}

fn word(mem: &dyn GuestMemory, at: u32) -> Result<u32, Cause> {
    mem.u32(at).map_err(unread)
}

/// The shader walk keeps the table in EDX across several lookups. Data
/// uses the unsigned low word, even when the group lookup sign-extends it.
fn tag_view<V: View>(mem: &dyn GuestMemory, table: u32, index: u32) -> Result<V, Cause> {
    word(mem, entry_layout::data_field(table, index)).map(V::at)
}

fn shader_block(mem: &dyn GuestMemory, table: u32, index: u32) -> Result<ShadPostprocess, Cause> {
    let shader = tag_view::<Shad>(mem, table, index)?;
    word(mem, shader.addr_of(Shad::POSTPROCESS)).map(ShadPostprocess::at)
}

/// `0x0003bea0` (Code, `0x0003bea0..0x0003beff`): the frame's first call
/// (the flag [`TARGET_COPIED`] clear) writes the cache's restore list and
/// clears the cache (`0x00016b10`, `frame_step::layer::clear_cache`), with
/// water in the BSP copies the bound colour into `Game(`[`COPY_INTO`]`)`
/// (`0x000352e0(0x16, 1)`, then the view's target bound again), sets the
/// flag and the draw byte and clears the cache again. Later calls return
/// at once. `copy_cache`, `copy_restore` and `copy_target` are the refusals.
fn first_copy(mem: &mut dyn GuestMemory, device: &dyn Device) -> Result<(), Cause> {
    if mem.u8(TARGET_COPIED).map_err(unread)? != 0 {
        return Ok(());
    }
    let host = device.host();
    let open = crate::open_shader::read(&*mem).map_err(|_| "copy_cache")?;
    if let Some(open) = &open
        && !host.restore(mem, &open.writes)
    {
        return Err("copy_restore");
    }
    let bsp = word(mem, BSP)?;
    if word(mem, bsp.wrapping_add(WATER_COUNT))? as i32 > 0 && !host.copy_view(mem, COPY_INTO) {
        return Err("copy_target");
    }
    let unwritable = |_: MemFault| "unwritable";
    mem.set_u8(TARGET_COPIED, 1).map_err(unwritable)?;
    mem.set_u8(engine::render_loop::layer::DRAW_FLAG, 1).map_err(unwritable)?;
    crate::frame_step::layer::clear_cache(mem).map_err(unwritable)
}

/// The block whose first word is shader `index`'s template
/// (`0x0003c439..0x0003c47b`): a `shad`'s `+0x24`. For `MTRP` and `3trp`,
/// `0x00137bd0` hands the index to the group's static object (`[vtable +
/// 0x50]`, `0x002243a0`: the index at `+4`, its data at `+8`) and
/// `[vtable + 0x28]` gives the block: 3trp's (`0x002242a0`) its data's
/// `+0x90`, MTRP's (`0x00224d70`) the `+0x24` of the shader its data's
/// `+0x1c` names.
fn template_block(mem: &mut dyn GuestMemory, index: u32) -> Result<(ShadPostprocess, u32), Cause> {
    let table = word(mem, TAGS)?;
    let slot = i32::from(index as i16) as u32;
    let entry = TagEntry::at(table.wrapping_add(slot.wrapping_mul(TagEntry::SIZE)));
    let group = word(mem, entry.addr_of(TagEntry::GROUP))?;
    let object = match group {
        GROUP_3TRP => OBJECT_3TRP,
        GROUP_MTRP => OBJECT_MTRP,
        _ => return Ok((shader_block(mem, table, index)?, table)),
    };

    // 0x2243a0 publishes the index before the data load, even if it faults.
    let table = word(mem, TAGS)?;
    let unwritable = |_: MemFault| "unwritable";
    mem.set_u32(object.wrapping_add(4), index).map_err(unwritable)?;
    let data = word(mem, entry_layout::data_field(table, index))?;
    mem.set_u32(object.wrapping_add(8), data).map_err(unwritable)?;
    let block = if group == GROUP_3TRP {
        let particle = Prt3::at(data);
        ShadPostprocess::at(word(mem, particle.addr_of(Prt3::POSTPROCESS))?)
    } else {
        let model = PRTM::at(data);
        let shader = word(mem, model.addr_of(PRTM::SHADER))?;
        shader_block(mem, word(mem, TAGS)?, shader)?
    };
    // 0x3c477 reloads EDX only on the virtual path.
    Ok((block, word(mem, TAGS)?))
}

/// The first LOD's ocean layer, first pass and first implementation
/// (`0x0003c439..0x0003c4d6`). The guest uses only the packed range starts.
pub fn shader(mem: &mut dyn GuestMemory, index: u32) -> Result<Shader, Cause> {
    let (block, table) = template_block(mem, index)?;
    let template = tag_view::<Stem>(mem, table, word(mem, block.addr_of(ShadPostprocess::TEMPLATE))?)?;
    let compiled = StemPostprocess::at(word(mem, template.addr_of(Stem::POSTPROCESS))?);
    let lod = StemPostprocessLods::at(word(mem, compiled.addr_of(StemPostprocess::LODS))?);
    let first = |at| mem.u16(at).map(|v| u32::from(IndexRange::decode(v).start)).map_err(unread);
    let base = first(lod.addr_of(StemPostprocessLods::LAYERS))?;
    let layers = word(mem, compiled.addr_of(StemPostprocess::LAYERS))?;
    let passes = word(mem, compiled.addr_of(StemPostprocess::PASSES))?;
    let offset = (base + OCEAN_LAYER as u32) * StemPostprocessLayers::SIZE;
    let layer = StemPostprocessLayers::at(layers.wrapping_add(offset));
    let offset = first(layer.addr_of(StemPostprocessLayers::PASSES))? * StemPostprocessPasses::SIZE;
    let pass = StemPostprocessPasses::at(passes.wrapping_add(offset));
    let tag = tag_view::<Spas>(mem, table, word(mem, pass.addr_of(StemPostprocessPasses::PASS))?)?;
    let post = SpasPostprocess::at(word(mem, tag.addr_of(Spas::POSTPROCESS))?);
    let implementation = SpasPostprocessImplementations::at(word(mem, post.addr_of(SpasPostprocess::IMPLEMENTATIONS))?);
    Ok(Shader {
        index,
        word: word(mem, implementation.addr_of(SpasPostprocessImplementations::VERTEX_SHADER))?,
        flags: word(mem, implementation.addr_of(SpasPostprocessImplementations::IMPLEMENTATION_FLAGS))?,
        esi: layers,
        ecx: tag.addr,
        edx: post.addr,
    })
}

/// Stamp in guest order (`0x3c5a9..0x3c630`). Both signed counts and
/// both array addresses are live across calls to the texture cache.
fn stamp_images(
    mem: &mut dyn GuestMemory,
    index: u32,
    mut stamp: impl FnMut(&mut dyn GuestMemory, u32) -> Result<bool, Cause>,
) -> Result<Ended, Cause> {
    let block = shader_block(mem, word(mem, TAGS)?, index)?;
    let mut i = 0i32;
    loop {
        let count = word(mem, block.addr_of(ShadPostprocess::BITMAPS_COUNT))?;
        if i >= count as i32 {
            return Ok(Ended { eax: (i as u32 & !0xff) | 1, ecx: count });
        }
        let elements = word(mem, block.addr_of(ShadPostprocess::BITMAPS))?;
        let offset = (i as u32).wrapping_mul(ShadPostprocessBitmaps::SIZE);
        let element = ShadPostprocessBitmaps::at(elements.wrapping_add(offset));
        let bitmap = word(mem, element.addr_of(ShadPostprocessBitmaps::BITMAP))?;
        i += 1;
        if bitmap == u32::MAX {
            continue;
        }
        let data = tag_view::<Bitm>(mem, word(mem, TAGS)?, bitmap)?;
        let mut n = 0i32;
        while n < word(mem, data.addr_of(Bitm::IMAGES_COUNT))? as i32 {
            let images = word(mem, data.addr_of(Bitm::IMAGES))?;
            let image = images.wrapping_add((n as u32).wrapping_mul(BitmImages::SIZE));
            if image != 0 {
                stamp(mem, image)?;
            }
            n += 1;
        }
    }
}

/// The ocean of `definition`, the bound target's alpha cleared first when
/// `clear`, entered with ECX `ecx`: the body's steps, then what it
/// returns.
pub fn run(mem: &mut dyn GuestMemory, device: &mut dyn Device, definition: u32, clear: bool, ecx: u32) -> Result<Ended, Cause> {
    let d = definition;
    let (mxcsr, control) = device.fp();
    let mut mx = *mxcsr;
    let grid = ocean_grid::grid(mem, d, &mut mx, control, device.lens());
    *device.fp().0 = mx;
    // A built grid leaves ECX 0; a skipped one the entry's.
    let ecx = match grid.unwrap_or_else(|e| grid_unported(grid_cause(e))) {
        ocean_grid::Grid::Built { widened, .. } => {
            crate::scene_step::count_ocean_grid(widened);
            0
        }
        ocean_grid::Grid::Skipped => ecx,
    };
    // Retail's gates (`0x0003c270`, `0x0012de70`): each closed one is
    // counted by name (`render.stats`' `water.refused`).
    if !device.visible(mem, d)? {
        crate::water_stats::refused("ocean_occluded", 1);
        return stamps_then_return(mem, d, ecx);
    }
    match cache::resident(mem, d.wrapping_add(GEOMETRY_BLOCK))? {
        cache::Block::Resident => {}
        // Retail loads the block and waits for it; the native draw reads
        // the section from the map, not the guest's copy ([`cache`]).
        cache::Block::Cold => crate::water_stats::drawn("oceans_block_cold"),
        cache::Block::Empty => {
            crate::water_stats::refused("ocean_empty_block", 1);
            return stamps_then_return(mem, d, ecx);
        }
    }
    let index = word(mem, d.wrapping_add(SHADER))?;
    if index == u32::MAX {
        crate::water_stats::refused("ocean_no_shader", 1);
        return stamps_then_return(mem, d, ecx);
    }
    let s = shader(mem, index)?;
    // The copy into target 0x16 goes first, then the reflection into 0x15.
    if s.copies() {
        first_copy(mem, device)?;
    }
    if s.passes() {
        reflection::pass(mem, device, d)?;
    }
    if clear {
        let (host, scratch) = (device.host(), device.scratch());
        crate::native_targets::cut_clear(mem, host, 0x10, 0x00ff_ffff, 0, 0, scratch)
            .map_err(|cause| if cause == "device" { "clear" } else { cause })?;
    }
    let draw = draw_of(mem, d, index, s.flags, clear)?;
    device.draw(mem, &draw)?;
    // The stage is pushed; `drawn.oceans` is counted when the render
    // thread records it (`native_ocean_glue`).
    crate::water_stats::drawn("ocean_stages");
    stamps_then_return(mem, d, ecx)
}

/// The draw of `definition` with shader `index` (flags `flags`): the
/// record (`crate::scene_step::ocean_record`).
pub fn draw_of(mem: &dyn GuestMemory, definition: u32, index: u32, flags: u32, clear: bool) -> Result<Draw, Cause> {
    let ocean = crate::scene_step::ocean_record(mem, definition, index, flags, clear).ok_or("structure")?;
    Ok(Draw { ocean })
}

/// The stamps, then the return (`ecx` what ECX holds when the shader is
/// -1 and no loop runs).
fn stamps_then_return(mem: &mut dyn GuestMemory, definition: u32, ecx: u32) -> Result<Ended, Cause> {
    let index = word(mem, definition.wrapping_add(SHADER))?;
    if index == u32::MAX {
        return Ok(Ended { eax: (index & !0xff) | 1, ecx });
    }
    stamp_images(mem, index, cache::stamp)
}

#[cfg(test)]
mod tests;
