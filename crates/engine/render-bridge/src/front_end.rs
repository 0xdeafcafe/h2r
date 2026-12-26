//! The render front-end's remaining entries, answered in Rust in every
//! profile (docs/recompiler/emit/lift-pruning.md, "The replaced list"; the holders
//! are in docs/engine/notes/2026-11-29-render-front-end-holders.md).
//!
//! Each entry below is a guest function the lift kept because a table or a
//! kept caller reached it. Its answer is Rust: the state work the body did
//! that the game or a native stage still reads, with the guest helpers it
//! called made as calls ([`GUEST_CALLS`]); and nothing for what only fed the
//! NV2A push buffer or the D3D state the native renderer never reads. A draw
//! no stage owns logs once and draws nothing ([`crate::gap`]). No answer runs
//! the entry's own body.
//!
//! | Entry | Answer |
//! |---|---|
//! | `0x1fa30` HUD text draw | the call of `0x1fa50` it makes, as it makes it |
//! | `0x1fb10` HUD widget text | a gap: only the HUD walk's text widget calls it, and the native HUD walk draws widgets itself |
//! | `0x1eb00`, `0x1ed70`, `0x1ee50` screen draw begin, commit, end | the batch's two flag bytes; the push-buffer words they write have no reader |
//! | `0x1bbd0` layer begin | the draw byte and the shader-draw cache's clear, as `LAYER_SETUP` leaves them |
//! | `0x1d6d0`, `0x2b460`, `0x1c1a0` ceil, floor, fabs | the float answer in `st(0)` |
//! | `0x131b20` colour unpack | the four floats |
//! | `0x1358c0` format bits | the table word |
//! | `0x461c0` sphere test, `0x358d0` swizzle | the answer, over `engine`'s swizzle |
//! | `0x15d00` push-buffer reserve | failure: there is no push buffer |
//! | `0x25ca0` particle `c[15]` | nothing: the particle stage draws with its own constants |
//! | `0x3eb20`, `0x3eb70` viewer cluster, local size scale | the answers, over `sim_effects::visibility` |
//! | `0x43890`, `0x43990`, `0x43970` decal pool | the pool's game-state setup, its frame reset and its callbacks |
//! | `0x2e1e0` flare owner free | the entries of that owner freed |
//! | `0x47870` antenna draw | nothing: its entry's callback draws nothing |
//! | `0x2b5d0` render views | a gap: the frame step makes the views |
//! | `0x22590`, `0x226c0`, `0x226a0` render map slots | game-state work and helper calls |
//! | `0x226b0` dispose structure BSP | [`reset_flare_pool`] clears the flare hash table and rebuilds its free list |
//! | `0x2b4a0`, `0x2b5c0`, `0x2b540`, `0x2b5a0` object render cache slots | game-state work and helper calls |
//! | `0x3d380` forget object render caches | `-1` in every object's `+0xcc` |
//! | `0x28980`, `0x28950` loading start and close | the widget's state words ([`loading_start`], [`loading_finish`]), on a profile with no loading widget |
//!
//! Not here: `0x2cbf0` and `0x4b5d0`. The GPU profile still runs them under
//! the guest object setup `0x133790` when a call cannot be built in Rust
//! (`native_scene_lists::setup`), so their answer is that setup's port.

use guest_layout::entry::{self, Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret, f80_from_f32};
use guest_layout::game_state;
use guest_layout::global::{GAME_STATE_ALLOCATOR, GAME_STATE_BASE, GAME_STATE_TOP};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{self, Loc, Point, Sig};
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, GuestFault};
use sim_core::hash_table_reset as hash;

use crate::frame_step::layer;

mod object_render_cache;
mod shader_externals;
mod transparent_planes;

pub const ID: &str = "render-front-end";

const DOC: &str = "docs/recompiler/emit/lift-pruning.md";

macro_rules! entry_point {
    ($(#[$doc:meta])* $name:ident, $addr:expr, [$(($arg:literal, $loc:expr)),* $(,)?], $pop:expr) => {
        $(#[$doc])*
        pub const $name: Point =
            Point::new(stringify!($name), $addr, Sig::Fn { args: &[$(($arg, $loc)),*], ret: None, pop: $pop }, DOC);
    };
}

entry_point!(
    /// The screen draw's begin (`0x1eb00`): the push buffer's batch.
    SCREEN_DRAW_BEGIN, 0x0001_eb00, [], 0
);
entry_point!(
    /// The screen draw's commit (`0x1ed70`): the vertex words and the tint.
    SCREEN_DRAW_COMMIT, 0x0001_ed70, [("colour", Loc::Eax), ("count", Loc::Stack(0)), ("points", Loc::Stack(1))], 8
);
entry_point!(
    /// The screen draw's end (`0x1ee50`).
    SCREEN_DRAW_END, 0x0001_ee50, [], 0
);
entry_point!(
    /// A layer draw's begin (`0x1bbd0`): the draw byte and the shader-draw cache.
    LAYER_DRAW_BEGIN, 0x0001_bbd0, [], 0
);
entry_point!(
    /// The HUD widget's text draw (`0x1fb10`): ECX the string.
    HUD_WIDGET_TEXT, 0x0001_fb10, [("text", Loc::Ecx), ("rect", Loc::Stack(0)), ("scale", Loc::Stack(1))], 8
);
entry_point!(
    /// The CRT's `ceil` on a float, the result in `st(0)`.
    CEIL_F32, 0x0001_d6d0, [("value", Loc::Stack(0))], 4
);
entry_point!(
    /// The CRT's `floor` on a float, the result in `st(0)`.
    FLOOR_F32, 0x0002_b460, [("value", Loc::Stack(0))], 0
);
entry_point!(
    /// `fabs` on a float, the result in `st(0)`.
    FABS_F32, 0x0001_c1a0, [("value", Loc::Stack(0))], 0
);
entry_point!(
    /// An ARGB word to four floats (`+0` alpha, `+4` red, `+8` green, `+0xc` blue).
    COLOUR_UNPACK, 0x0013_1b20, [("out", Loc::Eax), ("argb", Loc::Ecx)], 0
);
entry_point!(
    /// The bits per pixel of a bitmap format (`0x453550`).
    FORMAT_BITS, 0x0013_58c0, [("format", Loc::Ecx)], 0
);
entry_point!(
    /// Whether the second point is within the radius of the first.
    SPHERE_CONTAINS, 0x0004_61c0, [("a", Loc::Eax), ("b", Loc::Ecx), ("radius", Loc::Stack(0))], 4
);
entry_point!(
    /// A push-buffer reservation of ESI words, the space to `[EDI]`.
    PUSH_RESERVE, 0x0001_5d00, [("words", Loc::Esi), ("out", Loc::Edi)], 0
);
entry_point!(
    /// The particle draw's `c[15]` upload.
    PARTICLE_C15, 0x0002_5ca0, [("flag", Loc::Al)], 0
);
entry_point!(
    /// Whether an effect's cluster is the viewer's.
    CLUSTER_IS_VIEWERS, 0x0003_eb20, [("cluster", Loc::Edx)], 0
);
entry_point!(
    /// The viewer's local-space size scale (`xmm0`).
    LOCAL_SIZE_SCALE, 0x0003_eb70, [], 0
);
entry_point!(
    /// The decal pool made in game state.
    DECAL_POOL_MAKE, 0x0004_3890, [], 0
);
entry_point!(
    /// The decal pool's frame reset.
    DECAL_FRAME_RESET, 0x0004_3990, [], 0
);
entry_point!(
    /// The decal pool's two callbacks stored (the table's slot).
    DECAL_CALLBACKS, 0x0004_3970, [("arg", Loc::Stack(0))], 4
);
entry_point!(
    /// The flare entries of one owner freed (from `object_new`).
    FLARES_FREE_OWNER, 0x0002_e1e0, [("owner", Loc::Eax)], 0
);
entry_point!(
    /// The antenna widget's sorted entry.
    ANTENNA_QUEUE, 0x0004_7870, [("position", Loc::Esi), ("owner", Loc::Edi), ("a", Loc::Stack(0)), ("b", Loc::Stack(1))], 8
);
entry_point!(
    /// The render map slot `initialize_for_new_map`.
    RENDER_MAP_INIT, 0x0002_2590, [], 0
);
entry_point!(
    /// The render map slot `dispose_from_old_map`.
    RENDER_MAP_DISPOSE, 0x0002_26c0, [], 0
);
entry_point!(
    /// The render map slot `initialize_for_new_structure_bsp`.
    RENDER_BSP_INIT, 0x0002_26a0, [], 0
);
entry_point!(
    /// The render map slot `dispose_from_old_structure_bsp`.
    RENDER_BSP_DISPOSE, 0x0002_26b0, [], 0
);
entry_point!(
    /// The object render cache slot `initialize_for_new_map`.
    OBJECT_CACHE_INIT, 0x0002_b4a0, [], 0
);
entry_point!(
    /// The object render cache slot `dispose_from_old_map`.
    OBJECT_CACHE_DISPOSE, 0x0002_b5c0, [], 0
);
entry_point!(
    /// The object render cache slot `initialize_for_new_structure_bsp`.
    OBJECT_CACHE_BSP_INIT, 0x0002_b540, [], 0
);
entry_point!(
    /// The object render cache slot `dispose_from_old_structure_bsp`.
    OBJECT_CACHE_BSP_DISPOSE, 0x0002_b5a0, [], 0
);
entry_point!(
    /// Every object's render cache handle forgotten (table `0x46e368`).
    OBJECT_CACHES_FORGET, 0x0003_d380, [("arg", Loc::Stack(0))], 4
);

/// The guest functions the answers call.
pub const GUEST_CALLS: &[u32] = &[
    0x0001_fa50, // the HUD text draw
    points::RASTERIZER_POOL_DISPOSE.base,
    points::LAYER_SETUP.base,
    points::FREE_FAILED.base,
    VIRTUAL_ALLOC,
    OBJECT_NEXT,
    POOL_CREATE,
    POOL_RESET,
    LISTS_REBUILD,
    SECTIONS_RESET,
    DEVICE_BUFFERS_CREATE,
    DEVICE_BUFFERS_DISPOSE,
    DATUM_ARRAY_RESET,
    // Stored, not called: `decal_callbacks` writes them into the decal
    // pool's record and the guest calls them through it. Their only holder
    // in the image is the replaced `0x43970`, so undeclared they are left
    // out of the lift.
    DECAL_CALLBACK_A,
    DECAL_CALLBACK_B,
];

/// The guest's scene chain, declared replaced: the functions that held the
/// residual D3D sites of a view (the five base target selections
/// `0x2bde2`, `0x2be83`, `0x2bf0e`, `0x2bf7f`, `0x2bfe3`, the clear
/// `0x2be01`, the scene exit `0x13630` and the alternate view's view setup,
/// UI call and finish `0x2c863`, `0x2c884`, `0x2c889`). Every direct caller
/// of each is another entry of the list, `render_views` `0x2b5d0` (a gap
/// above) or the frame step's outside view `0x2232a0` (Rust,
/// `one_frame::menu`), so nothing runs them: `one_frame` makes the views,
/// and the target selects, clears and query are frame ops and stages
/// (`native_targets`, `native_flare_query`). A call that did arrive stops
/// by name (`Event::Pruned`), and the lift leaves the bodies, and what only
/// they reach, out (docs/recompiler/emit/lift-pruning.md, "The replaced list").
///
/// | Entry | Guest | Its callers |
/// |---|---|---|
/// | `0x2b790` | `render_game_view` | `0x2b5d0`, `0x25820` (itself called only by `0x2b5d0`) |
/// | `0x2c790` | the alternate view | `0x2b5d0` |
/// | `0x2ba10`, `0x2b990`, `0x2b720` | the game view's steps | `0x2b790` |
/// | `0x13680` | the scene begin wrapper | `0x2ba10` |
/// | `0x2bcd0` | `render_scene_passes` | `0x13680`, the side view `0x2c560` (Rust) |
/// | `0x13630` | the scene exit | `0x2bcd0` |
/// | `0x2c8a0` | the outside view's body | `0x2232a0` (Rust) |
pub const SCENE_CHAIN: &[(u32, &str)] = &[
    (0x0002_b790, "render game view"),
    (0x0002_c790, "render alternate view"),
    (0x0002_ba10, "game view steps"),
    (0x0002_b990, "game view scene call"),
    (0x0002_b720, "game view helper"),
    (0x0001_3680, "scene begin wrapper"),
    (0x0002_bcd0, "render scene passes"),
    (0x0001_3630, "scene exit"),
    (0x0002_c8a0, "outside view body"),
];

/// `0x1fa50`: the plain text draw.
const TEXT_DRAW: u32 = 0x0001_fa50;
/// The allocator wrapper over `NtAllocateVirtualMemory`.
const VIRTUAL_ALLOC: u32 = 0x0033_12cc;
/// The object iterator: ESP+4 its state, EAX the next body or 0.
const OBJECT_NEXT: u32 = 0x000b_aeb0;
/// `0x13d170`: the page pool's constructor, a Rust entry
/// (`sim_bridge::sim_page_pool`, docs/engine/sim-effects/page-pool.md) the
/// call reaches.
const POOL_CREATE: u32 = 0x0013_d170;
/// `0x13d230`: the page pool's renumber, also a Rust entry.
const POOL_RESET: u32 = 0x0013_d230;
/// The render map's remaining guest per-BSP rebuilds.
const LISTS_REBUILD: u32 = 0x0001_5b70;
const SECTIONS_RESET: u32 = 0x0003_6ab0;
/// `0x3b8a0`, `0x3b950`: the three batch buffers made and freed.
const DEVICE_BUFFERS_CREATE: u32 = 0x0003_b8a0;
const DEVICE_BUFFERS_DISPOSE: u32 = 0x0003_b950;
/// `0x16b7a0`: a data array made valid and empty (ESI the array).
const DATUM_ARRAY_RESET: u32 = 0x0016_b7a0;

/// The loading widget's words (`0x28950`, `0x28980`).
pub const LOADING_STARTED: u32 = 0x0046_70cc;
pub const LOADING_ACTIVE: u32 = 0x0046_70cd;
pub const LOADING_PROGRESS: u32 = 0x0046_70d0;
pub const LOADING_START: u32 = 0x0046_70d8;
pub const LOADING_SWEEP: u32 = 0x0046_70dc;
pub const LOADING_DURATION: u32 = 0x0046_70e0;
/// The six words `0x28950` zeroes.
pub const LOADING_STATE_WORDS: [u32; 6] =
    [0x0046_70cc, 0x0046_70d0, 0x0046_70d4, 0x0046_70d8, 0x0046_70dc, 0x0046_70e0];
/// The three words `0x28980` zeroes first.
const LOADING_NEIGHBOURS: u32 = 0x004b_99a0;
/// The draw's state, `0x13` words, zeroed by `0x28950`.
pub const LOADING_DRAW_STATE: u32 = 0x004b_99b0;
/// The game clock (`0x00146630`): a flag byte, its tick scale at `+4`, the
/// tick count at `+8`.
pub const GAME_CLOCK: u32 = 0x0051_0c54;

/// `0x146630`: the game clock in seconds, 0 with no clock running.
pub fn game_clock(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    let at = mem.u32(GAME_CLOCK)?;
    if at == 0 || mem.u8(at)? == 0 {
        return Ok(0.0);
    }
    Ok(mem.i32(at + 8)? as f32 * mem.f32(at + 4)?)
}

/// `0x28980` (ECX the progress float's address): the widget opens.
pub fn loading_start(mem: &mut dyn GuestMemory, progress: u32) -> Result<(), MemFault> {
    mem.write(LOADING_NEIGHBOURS, &[0; 12])?;
    mem.set_u8(LOADING_STARTED, 1)?;
    mem.set_u8(LOADING_ACTIVE, 1)?;
    mem.set_u32(LOADING_PROGRESS, progress)?;
    let now = game_clock(mem)?;
    mem.set_f32(LOADING_START, now)?;
    mem.set_f32(LOADING_SWEEP, 0.0)?;
    mem.set_f32(LOADING_DURATION, 0.0)
}

/// `0x28950`: the widget closes. The last `rep stosd` takes the draw
/// state's `0x13` words.
pub fn loading_finish(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for at in LOADING_STATE_WORDS {
        mem.set_u32(at, 0)?;
    }
    mem.write(LOADING_DRAW_STATE, &[0; 0x13 * 4])
}

/// `0x131b20`: the four bytes of `argb` as floats at `out`, each the byte
/// times the constant at `0x45dbb4` (the guest's `fild`, `fmul`, `fstp`: the
/// product of a byte and a float is exact, so one f32 multiply rounds as it
/// does).
pub fn colour_unpack(mem: &mut dyn GuestMemory, out: u32, argb: u32) -> Result<(), MemFault> {
    let scale = mem.f32(0x0045_dbb4)?;
    for (n, shift) in [24u32, 16, 8, 0].into_iter().enumerate() {
        let byte = (argb >> shift) & 0xff;
        mem.set_f32(out.wrapping_add(4 * n as u32), byte as f32 * scale)?;
    }
    Ok(())
}

/// `0x1358c0`: the bits per pixel of format `ecx` (the word table at
/// `0x453550`, sign-extended), 0 for the format `0xffff`.
pub fn format_bits(mem: &dyn GuestMemory, ecx: u32) -> Result<u32, MemFault> {
    let format = ecx as u16;
    if format == 0xffff {
        return Ok(0);
    }
    let at = 0x0045_3550u32.wrapping_add((i32::from(format as i16) as u32).wrapping_mul(2));
    Ok(i32::from(mem.u16(at)? as i16) as u32)
}

/// `0x461c0`: the squared distance of `a` from `b` against the radius
/// squared, in the guest's order (`x`, `z`, then `y`). A NaN is outside.
pub fn sphere_contains(mem: &dyn GuestMemory, a: u32, b: u32, radius: f32) -> Result<bool, MemFault> {
    let [ax, ay, az] = mem.vec3(a)?;
    let [bx, by, bz] = mem.vec3(b)?;
    let (dx, dy, dz) = (ax - bx, ay - by, az - bz);
    let distance = (dx * dx + dz * dz) + dy * dy;
    Ok(radius * radius >= distance)
}

/// The flare entries: from `0x51f40c`, `0x20` bytes each, the head's bit 4
/// in use, its bits 6 to 17 the owner; their count at `0x5233ec`.
const FLARE_ENTRIES: u32 = 0x0051_f40c;
const FLARE_COUNT: u32 = 0x0052_33ec;
/// Three 64-byte bitmaps; entry `i` is bit `i` of each (`0x5233f0`).
const FLARE_BITMAPS: u32 = 0x0052_33f0;

pub use sim_effects::occlusion;

struct LiveQueries<'a>(&'a mut dyn GuestMemory);

impl occlusion::Store for LiveQueries<'_> {
    type Error = MemFault;

    fn ended(&mut self, offset: u32) -> Result<u32, MemFault> {
        self.0.u32(FLARE_BITMAPS.wrapping_add(offset))
    }

    fn set_ended(&mut self, _: u32, offset: u32, bits: u32) -> Result<(), MemFault> {
        self.0.set_u32(FLARE_BITMAPS.wrapping_add(offset), bits)
    }

    fn reset(&mut self, offset: u32, reset: occlusion::Reset) -> Result<(), MemFault> {
        let entry = FLARE_ENTRIES.wrapping_add(offset);
        self.0.write(entry, &[0; 32])?;
        self.0.set_u32(entry.wrapping_add(4), reset.apply(0))
    }
}

/// `0x20e50` (`RASTERIZER_BIT_CLEAR`): entry `index` freed: its bit cleared
/// in the three bitmaps, its eight words zeroed, and `0xff80` set in the
/// second.
pub fn flare_free(mem: &mut dyn GuestMemory, index: u32) -> Result<(), MemFault> {
    occlusion::Query::new(index as i32).clear(&mut LiveQueries(mem))
}

/// `0x2e1e0` (`object_new`'s free of a reused index, EAX the handle): every
/// flare entry in use whose owner is the handle's index freed.
pub fn flares_free_owner(mem: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    if handle == u32::MAX {
        return Ok(());
    }
    let owner = handle & 0xffff;
    let mut index = 0u32;
    while (index as i32) < mem.i32(FLARE_COUNT)? {
        let head = mem.u32(FLARE_ENTRIES.wrapping_add(index << 5))?;
        if head & 0x10 != 0 && owner == (head >> 6) & 0xfff {
            flare_free(mem, index)?;
        }
        index += 1;
    }
    Ok(())
}

/// The viewer's cluster state (`0x3eb20`, `0x3eb70`): the valid byte and
/// the index into the cluster array.
const VIEWER_VALID: u32 = 0x004b_9ee9;
const VIEWER_INDEX: u32 = 0x004b_9eec;
/// `[0x4e0350]`: the record whose `+8` count and `+0xc` rows hold each
/// cluster's tag handle (at `+4` of an 8-byte row).
const CLUSTER_RECORD: u32 = 0x004e_0350;
/// The tag datum table: 16-byte rows, the data at `+8`.
const TAG_TABLE: u32 = 0x004e_3b44;
const ONE: u32 = 0x0045_dbc0;

/// `0x3eb20` (EDX the cluster, sign-extended from a word): `sim_effects`'s
/// answer. A value no word sign-extends to is never the viewer's.
pub fn cluster_is_viewers(mem: &dyn GuestMemory, edx: u32) -> Result<bool, MemFault> {
    if i16::try_from(edx as i32).is_err() {
        return Ok(false);
    }
    sim_effects::visibility::cluster_visible(mem, edx as u16)
}

/// `0x3eb70`: the viewer's local-space size scale: the float at `+0x14` of
/// the viewer's cluster tag, or the constant `0x45dbc0` with no viewer.
pub fn local_size_scale(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    let one = mem.f32(ONE)?;
    if mem.u8(VIEWER_VALID)? == 0 {
        return Ok(one);
    }
    let index = mem.u32(VIEWER_INDEX)?;
    if index == u32::MAX {
        return Ok(one);
    }
    let record = mem.u32(CLUSTER_RECORD)?;
    let word = index as u16 as i16;
    let mut handle = u32::MAX;
    if word >= 0 {
        let at = i32::from(word);
        if at < mem.i32(record.wrapping_add(8))? {
            let rows = mem.u32(record.wrapping_add(0xc))?;
            handle = mem.u32(rows.wrapping_add((at as u32).wrapping_mul(8)).wrapping_add(4))?;
        }
    }
    let data = if handle == u32::MAX {
        0
    } else {
        let tags = mem.u32(TAG_TABLE)?;
        mem.u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))?
    };
    mem.f32(data.wrapping_add(0x14))
}

/// The render map's state: `[0x4e034c]` the engine globals (`+0x108` a
/// count, `+0x10c` the loading screen's record), `[0x485a80]` the screen
/// record the loading draw reads.
const ENGINE_GLOBALS: u32 = 0x004e_034c;
const SCREEN_RECORD: u32 = 0x0048_5a80;

/// `0x22590` after the glyph pool's release: the screen record named, the
/// fade record, the lens record and the flare pool at their start values,
/// the `0x1ff` flare entries freed.
pub fn render_map_reset(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let one = mem.f32(ONE)?;
    let fade = mem.u32(0x0050_93e0)?;
    if fade != 0 {
        mem.write(fade, &[0; 0xff * 4])?;
        for at in [0x180, 0x184, 0x188, 0x18c, 0x3f8] {
            mem.set_f32(fade.wrapping_add(at), one)?;
        }
    }
    let half = mem.f32(0x0045_dbbc)?;
    let record = mem.u32(0x0050_934c)?;
    mem.set_u32(record, 0)?;
    for at in [0x10, 0x18, 0x28, 0x30] {
        mem.set_f32(record.wrapping_add(at), half)?;
    }
    let lens = mem.f32(0x0045_dbcc)?;
    let state = mem.u32(0x0050_93e4)?;
    mem.set_u8(state, 0)?;
    mem.set_u8(state.wrapping_add(1), 0)?;
    for at in [0x04, 0x08, 0x0c, 0x10, 0x14] {
        mem.set_f32(state.wrapping_add(at), lens)?;
    }
    mem.set_u8(state.wrapping_add(0x18), 1)?;
    mem.set_u8(state.wrapping_add(0x19), 0)?;
    mem.set_f32(state.wrapping_add(0x1c), lens)?;
    mem.set_f32(state.wrapping_add(0x20), lens)?;
    mem.set_u8(state.wrapping_add(0x1a), 0)?;
    mem.write(0x0051_f408, &vec![0; 0x1030 * 4])?;
    for index in 0..0x1ff {
        flare_free(mem, index)?;
    }
    if fade != 0 {
        mem.set_f32(fade.wrapping_add(0x190), 0.0)?;
    }
    mem.set_u32(0x0048_5a58, 0)
}

/// `0x22590`'s first words: the loading screen's record, when the globals
/// name a count.
pub fn screen_record_set(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let globals = mem.u32(ENGINE_GLOBALS)?;
    let record = if mem.u32(globals.wrapping_add(0x108))? != 0 { mem.u32(globals.wrapping_add(0x10c))? } else { 0 };
    mem.set_u32(SCREEN_RECORD, record)
}

/// The decal pool: `[0x509448]` its geometry record, `[0x509444]` its stream
/// header, the allocation callbacks at `+0x20` and `+0x24`.
const DECAL_GEOMETRY: u32 = 0x0050_9448;
const DECAL_STREAM: u32 = 0x0050_9444;
/// The decal pool's stream, taken from the top of the game state.
const DECAL_STREAM_BYTES: u32 = 0x14000;
/// The decal pool's data array, from the game's allocator.
const DECAL_POOL_BYTES: u32 = 0x613c;
/// The object render cache's record, taken from the bottom of the game state.
const OBJECT_CACHE_RECORD_BYTES: u32 = 0x18;
const DECAL_CALLBACK_A: u32 = 0x0004_3820;
const DECAL_CALLBACK_B: u32 = 0x0004_3850;
/// The stamp's wrap value.
const STAMP_WRAP: u32 = 0x7fff_ffff;

/// `0x43970`: the two callbacks stored in the pool's geometry record. EAX
/// the record on return.
pub fn decal_callbacks(mem: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let geometry = mem.u32(DECAL_GEOMETRY)?;
    mem.set_u32(geometry.wrapping_add(0x20), DECAL_CALLBACK_A)?;
    mem.set_u32(geometry.wrapping_add(0x24), DECAL_CALLBACK_B)?;
    Ok(geometry)
}

/// `0x43990`'s words after the stamp: the eight draw words at `+0x44`.
pub fn decal_draw_words_reset(mem: &mut dyn GuestMemory, geometry: u32) -> Result<(), MemFault> {
    for n in 0..8 {
        mem.set_u32(geometry.wrapping_add(0x44 + 4 * n), STAMP_WRAP)?;
    }
    Ok(())
}

/// The object render cache's counters (`0x2b4a0`): the render frame count at
/// `0x4ba034`, the double at `0x4ba040` (from `0x45dbe0`), and the two rows
/// of `-1` at `0x4ba054` and `0x4ba064`.
pub fn object_cache_counters_reset(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.set_u32(0x004b_a034, 0)?;
    let double = mem.bytes(0x0045_dbe0, 8)?;
    mem.write(0x004b_a040, &double)?;
    mem.set_u32(0x004b_a038, 0)?;
    mem.set_u32(0x004b_a03c, 0)?;
    for at in [0x4ba054u32, 0x4ba058, 0x4ba05c, 0x4ba060, 0x4ba064, 0x4ba068, 0x4ba06c, 0x4ba070] {
        mem.set_u32(at, u32::MAX)?;
    }
    Ok(())
}

/// The object render cache `[0x509434]`: byte `+0x29` set for a BSP and
/// cleared when it is disposed.
const OBJECT_CACHE: u32 = 0x0050_9434;

/// `0x2b540`'s words around its call of `0x16b7a0`: the double, the BSP's
/// valid byte, and the three tables cleared after it. Returns the cache.
pub fn object_cache_bsp_begin(mem: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let double = mem.bytes(0x0045_dbe0, 8)?;
    let cache = mem.u32(OBJECT_CACHE)?;
    mem.write(0x004b_a040, &double)?;
    mem.set_u32(0x004b_a134, 0)?;
    mem.set_u8(cache.wrapping_add(0x29), 1)?;
    Ok(cache)
}

/// `0x2b540`'s words after the call: `0xc` words from `0x4b9970` and
/// `0x1aa` from `0x4c5018` zeroed, the first set to -1, and byte `0x5093fc`.
pub fn object_cache_bsp_tables_reset(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.write(0x004b_9970, &[0; 0xc * 4])?;
    mem.write(0x004c_5018, &vec![0; 0x1aa * 4])?;
    mem.set_u32(0x004b_9970, u32::MAX)?;
    mem.set_u8(0x0050_93fc, 0)
}

/// `0x2b5a0`: the cache's valid byte cleared.
pub fn object_cache_bsp_end(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let cache = mem.u32(OBJECT_CACHE)?;
    if cache != 0 && mem.u8(cache.wrapping_add(0x29))? != 0 {
        mem.set_u8(cache.wrapping_add(0x29), 0)?;
    }
    Ok(())
}

/// The screen batch's two flag bytes (`0x4b6294` set by begin and commit,
/// cleared by the end) and word (`0x4b6298`).
const BATCH_OPEN: u32 = 0x004b_6294;
const BATCH_PENDING: u32 = 0x004b_6298;

/// `0x1eb00`'s last words: the batch's pending word cleared and its open
/// byte set.
pub fn screen_draw_begin(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.set_u32(BATCH_PENDING, 0)?;
    mem.set_u8(BATCH_OPEN, 1)
}

/// `0x1ed70`'s last word: the open byte set (the end of its `0x1ef70`
/// call clears the pending word it did not set).
pub fn screen_draw_commit(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.set_u8(BATCH_OPEN, 1)
}

/// `0x1ee50`: the batch ended.
pub fn screen_draw_end(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    mem.set_u32(BATCH_PENDING, 0)?;
    mem.set_u8(BATCH_OPEN, 0)
}

fn fault(e: MemFault) -> GuestFault {
    GuestFault {
        addr: e.addr,
        len: e.len as usize,
        access: if e.write { Access::Write } else { Access::Read },
        reason: FaultReason::Unmapped,
    }
}

/// `v` pushed on the x87 stack as a callee leaves its `st(0)` result.
fn push_st0(cpu: &mut CpuAbi, v: f32) {
    let value = f80_from_f32(v);
    let top = (u32::from(cpu.x87.status >> 11) & (7 + 7)) & 7;
    cpu.x87.status = (cpu.x87.status & !0x3800) | ((top as u16) << 11);
    cpu.x87.st[top as usize] = value;
    cpu.x87.tag = (cpu.x87.tag & !(3 << (2 * top))) | (entry::x87_tag(value) << (2 * top));
}

/// `xmm0` holding the float `v` as a `movss` from memory leaves it.
fn scalar(v: f32) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&v.to_bits().to_le_bytes());
    out
}

async fn call(cx: &Cx, c: GuestCall) -> Result<entry::Regs, EntryError> {
    cx.call(c).await
}

async fn plain(cx: &Cx, addr: u32) -> Result<entry::Regs, EntryError> {
    call(cx, GuestCall::new(addr)).await
}

/// Bytes below the entry `ESP` a body keeps for an out word or a local its
/// callee reads.
const LOCALS: u32 = 0x10;

fn done(cx: &Cx, pop: u16) -> EntryResult {
    Ok(Ret::new(cx.entry().eax, pop))
}

fn text_draw(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        // The seven stack words `0x1fa30` pushes: the rectangle, five zeros
        // and the scale 1.0 (the fifth).
        let args = [e.eax, 0, 0, 0, 1.0f32.to_bits(), 0, 0];
        call(&cx, GuestCall::new(TEXT_DRAW).eax(e.eax).ecx(e.ecx).args(args)).await?;
        done(&cx, 0)
    })
}

fn hud_widget_text(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        crate::gap::once("hud widget text 0x1fb10: the native HUD walk draws a widget's text itself");
        done(&cx, 8)
    })
}

fn screen_begin(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(screen_draw_begin)?;
        done(&cx, 0)
    })
}

fn screen_commit(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(screen_draw_commit)?;
        done(&cx, 8)
    })
}

fn screen_end(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(screen_draw_end)?;
        done(&cx, 0)
    })
}

fn layer_begin(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(|m| m.set_u8(layer::DRAW_FLAG, 1))?;
        // `0x16b10` restores the render states of an open shader through
        // `0x18900` (written to the render-state words the native draws
        // read), so with one open the guest function runs.
        if cx.read(|m| m.u32(layer::SETUP + layer::SETUP_OPEN))? != 0 {
            call(&cx, GuestCall::new(points::LAYER_SETUP.base).esi(layer::SETUP)).await?;
        } else {
            cx.write(layer::clear_cache)?;
        }
        done(&cx, 0)
    })
}

fn colour_unpack_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        cx.write(|m| colour_unpack(m, e.eax, e.ecx))?;
        done(&cx, 0)
    })
}

fn format_bits_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let bits = cx.read(|m| format_bits(m, cx.entry().ecx))?;
        Ok(Ret::new(bits, 0))
    })
}

fn sphere_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let radius = f32::from_bits(cx.arg(0)?);
        let inside = cx.read(|m| sphere_contains(m, e.eax, e.ecx, radius))?;
        Ok(Ret::new(u32::from(inside), 4))
    })
}

fn swizzle_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let (height, out) = (cx.arg(0)? as u16, cx.arg(1)?);
        let spread = |m: &dyn GuestMemory, i: i32| {
            m.u16(engine::sim_lightmap::sample::SWIZZLE_SPREAD.wrapping_add((i as u32).wrapping_mul(2))).map(u32::from)
        };
        let (x, y) = cx.read(|m| {
            engine::sim_lightmap::sample::swizzle_pair(|i| spread(m, i), e.eax as u16, e.ecx as u16, e.edx as u16, height)
        })?;
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(out, x)?;
            m.set_u32(out.wrapping_add(4), y)
        })?;
        done(&cx, 8)
    })
}

fn push_reserve(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        // The reservation fails (`0x15d5e`): `[edi]` 0 and AL 0. No push
        // buffer exists, and each caller takes the failure as "draw nothing".
        let e = cx.entry();
        cx.write(|m| m.set_u32(e.edi, 0))?;
        Ok(Ret::new(e.eax & !0xff, 0))
    })
}

fn cluster_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let seen = cx.read(|m| cluster_is_viewers(m, e.edx))?;
        Ok(Ret::new((e.eax & !0xff) | u32::from(seen), 0))
    })
}

fn flares_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let handle = cx.entry().eax;
        cx.write(|m| flares_free_owner(m, handle))?;
        done(&cx, 0)
    })
}

fn render_map_init(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(screen_record_set)?;
        plain(&cx, points::RASTERIZER_POOL_DISPOSE.base).await?;
        cx.write(render_map_reset)?;
        done(&cx, 0)
    })
}

fn render_map_dispose(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        plain(&cx, points::RASTERIZER_POOL_DISPOSE.base).await?;
        cx.write(|m| m.set_u32(SCREEN_RECORD, 0))?;
        done(&cx, 0)
    })
}

fn render_bsp_init(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        plain(&cx, LISTS_REBUILD).await?;
        cx.write(transparent_planes::rebuild)?;
        plain(&cx, SECTIONS_RESET).await?;
        done(&cx, 0)
    })
}

struct FlareTable<'a> {
    mem: &'a mut dyn GuestMemory,
    base: u32,
}

impl hash::Table for FlareTable<'_> {
    type Error = MemFault;

    fn clear_storage(&mut self, storage: hash::Storage) -> Result<(), MemFault> {
        let start = self.base.wrapping_add(0x3c);
        for i in 0..storage.total_bytes / 4 {
            self.mem.set_u32(start.wrapping_add(4 * i), 0)?;
        }
        for i in (storage.total_bytes & !3)..storage.total_bytes {
            self.mem.set_u8(start.wrapping_add(i), 0)?;
        }
        Ok(())
    }

    fn entries(&mut self) -> Result<hash::Entries, MemFault> {
        Ok(hash::Entries {
            payload_bytes: self.mem.u32(self.base.wrapping_add(0x28))?,
            capacity: self.mem.i32(self.base.wrapping_add(0x24))?,
        })
    }

    fn clear_head(&mut self) -> Result<(), MemFault> {
        self.mem.set_u32(self.base.wrapping_add(0x38), 0)
    }

    fn set_free_head(&mut self, head: hash::Link) -> Result<(), MemFault> {
        self.mem.set_u32(self.base.wrapping_add(0x38), head.0)
    }

    fn free_head(&mut self) -> Result<hash::Link, MemFault> {
        self.mem.u32(self.base.wrapping_add(0x38)).map(hash::Link)
    }

    fn set_next(&mut self, entry: hash::Link, next: hash::Link) -> Result<(), MemFault> {
        self.mem.set_u32(entry.0.wrapping_add(8), next.0)
    }
}

/// Rebuild the flare pool free list in place. The pool base is the EDX
/// argument to the original hash table reset at `0x13e210`.
fn reset_flare_pool(mem: &mut dyn GuestMemory, base: u32) -> Result<(), MemFault> {
    use hash::Table;
    let mut table = FlareTable { mem, base };
    let entries = table.entries()?;
    let buckets = table.mem.u32(base.wrapping_add(0x20))?;
    let storage = hash::Storage::new(hash::Link(base.wrapping_add(0x3c)), buckets, entries);
    hash::reset(&mut table, storage)?;
    Ok(())
}

fn render_bsp_dispose(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let pool = cx.read(|m| m.u32(0x0051_f400))?;
        if pool != 0 {
            cx.write(|m| reset_flare_pool(m, pool))?;
        }
        done(&cx, 0)
    })
}

fn object_cache_init(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(object_cache_counters_reset)?;
        plain(&cx, DEVICE_BUFFERS_CREATE).await?;
        cx.write(object_render_cache::initialize)?;
        cx.write(shader_externals::initialize)?;
        // `0x2b4f2`..: a `0x18`-byte record carved from the game state, its
        // size added to the arena's checksum (`game_state::allocate_record`:
        // the cursor moves, the size word goes to the body's frame, then the
        // checksum folds that word).
        let size = cx.entry().esp.wrapping_sub(4);
        cx.write(|m| -> Result<(), MemFault> {
            let record = game_state::allocate_record(m, OBJECT_CACHE_RECORD_BYTES, size)?;
            m.set_u32(0x0050_942c, record)
        })?;
        done(&cx, 0)
    })
}

fn object_cache_dispose(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        plain(&cx, DEVICE_BUFFERS_DISPOSE).await?;
        cx.write(|m| m.set_u32(OBJECT_CACHE, 0))?;
        done(&cx, 0)
    })
}

fn object_cache_bsp_init(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let cache = cx.write(object_cache_bsp_begin)?;
        call(&cx, GuestCall::new(DATUM_ARRAY_RESET).esi(cache)).await?;
        cx.write(object_cache_bsp_tables_reset)?;
        done(&cx, 0)
    })
}

fn object_cache_bsp_dispose(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(object_cache_bsp_end)?;
        done(&cx, 0)
    })
}

fn object_caches_forget(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        // The iterator's state is four words under the entry ESP: -1, 0, -1
        // and the signature `0x86868686` (`0x3d38c`..`0x3d3a4`).
        let state = e.esp.wrapping_sub(0x10);
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(state, u32::MAX)?;
            m.set_u32(state.wrapping_add(4), 0)?;
            m.set_u32(state.wrapping_add(8), u32::MAX)?;
            m.set_u32(state.wrapping_add(0xc), 0x8686_8686)
        })?;
        loop {
            let body = call(&cx, GuestCall::new(OBJECT_NEXT).args([state]).reserve(LOCALS)).await?.eax;
            if body == 0 {
                break;
            }
            cx.write(|m| m.set_u32(body.wrapping_add(0xcc), u32::MAX))?;
        }
        Ok(Ret::new(e.eax, 4))
    })
}

fn decal_pool_make(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let mut pool = call(&cx, GuestCall::new(VIRTUAL_ALLOC).args([0, 0xc, 0x0010_1000, 4])).await?.eax;
        if pool == 0 {
            plain(&cx, points::FREE_FAILED.base).await?;
        }
        // Its `0x14000` bytes come from the top of the game state, and the
        // size goes to the checksum.
        let size = e.esp.wrapping_sub(4);
        let physical = cx.write(|m| -> Result<u32, MemFault> {
            m.set_u32(pool, 1)?;
            let top = m.u32(GAME_STATE_TOP.base)?.wrapping_add(DECAL_STREAM_BYTES);
            let base = m.u32(GAME_STATE_BASE.base)?;
            m.set_u32(GAME_STATE_TOP.base, top)?;
            m.set_u32(DECAL_STREAM, pool)?;
            m.set_u32(size, DECAL_STREAM_BYTES)?;
            Ok(base.wrapping_sub(top).wrapping_add(0x003f_e000))
        })?;
        // The block's size checksum over the word just stored.
        cx.write(|m| game_state::size_crc(m, DECAL_STREAM_BYTES))?;
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(pool.wrapping_add(8), 0)?;
            let kind = m.u32(pool)? & 0x7_0000;
            let base = if kind == 0x2_0000 { physical } else { physical & 0x0fff_ffff };
            m.set_u32(pool.wrapping_add(4), base)
        })?;
        // The pool's data array, made in the game's allocator: the
        // game-state one in Rust, any other through its own function.
        let (allocator, make) = cx.read(|m| -> Result<(u32, u32), MemFault> {
            let allocator = m.u32(GAME_STATE_ALLOCATOR.base)?;
            Ok((allocator, m.u32(m.u32(allocator)?)?))
        })?;
        let block = if make == game_state::ALLOCATE_ENTRY {
            cx.write(|m| game_state::allocate(m, DECAL_POOL_BYTES))?
        } else {
            call(&cx, GuestCall::new(make).ecx(allocator).args([DECAL_POOL_BYTES]).reserve(LOCALS)).await?.eax
        };
        call(
            &cx,
            GuestCall::new(POOL_CREATE)
                .args([block, 0x0045_08e0, 0x500, 6, 0x400, DECAL_CALLBACK_A, DECAL_CALLBACK_B, 0, allocator])
                .reserve(LOCALS),
        )
        .await?;
        cx.write(|m| -> Result<(), MemFault> {
            m.write(0x004c_8798, &[0xff; 0x400 * 4])?;
            m.set_u32(DECAL_GEOMETRY, block)
        })?;
        pool = e.eax;
        Ok(Ret::new(pool, 0))
    })
}

fn decal_frame_reset(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let geometry = cx.read(|m| m.u32(DECAL_GEOMETRY))?;
        let stamp = cx.read(|m| m.u32(geometry.wrapping_add(0x38)))?;
        if stamp == STAMP_WRAP {
            call(&cx, GuestCall::new(POOL_RESET).eax(geometry)).await?;
        } else {
            cx.write(|m| m.set_u32(geometry.wrapping_add(0x38), stamp.wrapping_add(1)))?;
        }
        cx.write(|m| decal_draw_words_reset(m, geometry))?;
        done(&cx, 0)
    })
}

fn decal_callbacks_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let geometry = cx.write(decal_callbacks)?;
        Ok(Ret::new(geometry, 4))
    })
}

fn gap_views(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        crate::gap::once("render views 0x2b5d0: the frame step makes the views");
        done(&cx, 12)
    })
}

fn nothing(pop: u16) -> impl Fn(Cx) -> EntryFuture + Send + Sync + 'static {
    move |cx| Box::pin(async move { done(&cx, pop) })
}

fn loading_start_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let progress = cx.entry().ecx;
        cx.write(|m| loading_start(m, progress))?;
        Ok(Ret::new(0, 0))
    })
}

fn loading_finish_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        cx.write(loading_finish)?;
        Ok(Ret::new(0, 0))
    })
}

/// Places one answer: an implementation that never runs the guest body.
fn on(b: &mut Builder, point: &'static Point, label: &'static str, f: impl Fn(Cx) -> EntryFuture + Send + Sync + 'static) {
    b.raw().implement_async(point, label, f).optional().replaces_guest();
}

/// The CRT-style float helpers: one stack float in, the answer in `st(0)`.
fn on_float(b: &mut Builder, point: &'static Point, label: &'static str, pop: u32, f: fn(f32) -> f32) {
    b.raw()
        .implement(point, label, move |cpu, ctx, _| {
            let bits = ctx.memory().u32(cpu.esp.wrapping_add(4))?;
            push_st0(cpu, f(f32::from_bits(bits)));
            ctx.memory().ret(cpu, pop)
        })
        .optional()
        .replaces_guest();
}

/// The render front-end's entries answered in Rust. Every profile has it:
/// `loading` says whether the loading entries are this feature's, which is
/// so wherever the campaign loading widget's own feature
/// (`native_hud::CampaignLoading`) is not registered.
pub struct FrontEnd {
    pub loading: bool,
}

impl Feature for FrontEnd {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The render front-end's remaining entries, answered in Rust").always_on().doc(DOC)
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(SnapshotPolicy::Stateless);
        b.calls_guest_slice(GUEST_CALLS);
        for &(addr, name) in SCENE_CHAIN {
            b.replaces_guest_at(addr, name);
        }
        // The UI draws.
        on(b, &points::HUD_TEXT_DRAW, "hud text draw", text_draw);
        on(b, &HUD_WIDGET_TEXT, "hud widget text", hud_widget_text);
        on(b, &SCREEN_DRAW_BEGIN, "screen draw begin", screen_begin);
        on(b, &SCREEN_DRAW_COMMIT, "screen draw commit", screen_commit);
        on(b, &SCREEN_DRAW_END, "screen draw end", screen_end);
        on(b, &LAYER_DRAW_BEGIN, "layer draw begin", layer_begin);
        on_float(b, &CEIL_F32, "ceil", 4, f32::ceil);
        on_float(b, &FLOOR_F32, "floor", 0, f32::floor);
        on_float(b, &FABS_F32, "fabs", 0, f32::abs);
        on(b, &COLOUR_UNPACK, "colour unpack", colour_unpack_entry);
        on(b, &FORMAT_BITS, "format bits", format_bits_entry);
        on(b, &SPHERE_CONTAINS, "sphere test", sphere_entry);
        on(b, &guest_layout::points::SWIZZLE_PAIR, "texel swizzle", swizzle_entry);
        // The effect callbacks. Nothing reads the push buffer, and the
        // particle stage draws with its own constants.
        on(b, &PUSH_RESERVE, "push buffer reserve", push_reserve);
        on(b, &PARTICLE_C15, "particle c15", nothing(0));
        on(b, &CLUSTER_IS_VIEWERS, "cluster is the viewer's", cluster_entry);
        b.raw()
            .implement(&LOCAL_SIZE_SCALE, "local size scale", |cpu, ctx, _| {
                let scale = local_size_scale(&*ctx.memory()).map_err(fault)?;
                cpu.xmm[0] = scalar(scale);
                ctx.memory().ret(cpu, 0)
            })
            .optional()
            .replaces_guest();
        on(b, &DECAL_POOL_MAKE, "decal pool make", decal_pool_make);
        on(b, &DECAL_FRAME_RESET, "decal frame reset", decal_frame_reset);
        on(b, &DECAL_CALLBACKS, "decal callbacks", decal_callbacks_entry);
        // The object callbacks. The antenna's entry draws nothing (its
        // callback `0x24dc50` is a bare `ret 8`), and sets no state but the
        // overflow byte `0x55e6c8`, which nothing reads.
        on(b, &FLARES_FREE_OWNER, "flares free owner", flares_entry);
        on(b, &ANTENNA_QUEUE, "antenna queue", nothing(8));
        on(b, &points::RENDER_VIEWS, "render views", gap_views);
        // The lifecycle slots.
        on(b, &RENDER_MAP_INIT, "render map init", render_map_init);
        on(b, &RENDER_MAP_DISPOSE, "render map dispose", render_map_dispose);
        on(b, &RENDER_BSP_INIT, "render bsp init", render_bsp_init);
        on(b, &RENDER_BSP_DISPOSE, "render bsp dispose", render_bsp_dispose);
        on(b, &OBJECT_CACHE_INIT, "object cache init", object_cache_init);
        on(b, &OBJECT_CACHE_DISPOSE, "object cache dispose", object_cache_dispose);
        on(b, &OBJECT_CACHE_BSP_INIT, "object cache bsp init", object_cache_bsp_init);
        on(b, &OBJECT_CACHE_BSP_DISPOSE, "object cache bsp dispose", object_cache_bsp_dispose);
        on(b, &OBJECT_CACHES_FORGET, "object caches forget", object_caches_forget);
        if self.loading {
            on(b, &points::UI_LOADING_START, "loading start", loading_start_entry);
            on(b, &points::UI_LOADING_CLOSE, "loading close", loading_finish_entry);
        }
        Ok(())
    }
}

#[cfg(test)]
mod initialization_differential;
#[cfg(test)]
mod tests;
