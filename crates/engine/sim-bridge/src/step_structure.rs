//! The active structure lent to a registered movement step
//! (`VehicleHost::step_structure`, `sim_objects::steps::StructureView`;
//! docs/games/h1/physics.md, "Collision queries").
//!
//! What the view holds and where each part is read:
//!
//! | Part | Read from | When |
//! |---|---|---|
//! | the structure | `[0x4e0348]` | every call (the key) |
//! | the collision BSP | `[sbsp + 0x18]` (the `+0x14` block's element), decoded by `Bsp::decode` | once per key |
//! | leaf clusters | `sbsp + 0x2c` count, `+0x30` leaves of 8 bytes, the cluster `i16` at `+0` | once per key |
//! | material names | `sbsp + 0x0c` count, `+0x10` rows of 20 bytes, the global material `i16` at `+8`; its name the string ID at `+0` of the globals' (`[0x4e034c]`) material `+0x150` rows of `0xb4`, named through the registered map strings | once per key |
//! | world bounds | `sbsp + 0x34`: x, y and z (min, max) | once per key |
//! | vehicle floor and ceiling | `sbsp + 0x1c`, `+0x20` (Halo 1's `sbsp + 0x10`, `+0x14`, which the converter writes there) | once per key |
//! | breakable mask | `[0x4ed280] + 32 * [0x4686c4] + 1`, eight words (`0x184000`'s structure mask) | every call |
//!
//! The key is the collision and map epochs (`sim_collision::EPOCH`,
//! `sim_world::map_epoch`), the structure, its BSP's address and the BSP
//! header's words: a structure switch, a map load, a snapshot load or an
//! edited header reads the tables again. A key whose BSP does not decode
//! is kept as a refusal, so a bad structure costs one decode, not one a
//! tick. The tables are kept in an `Arc` the call clones; the step borrows
//! them, so a tick copies only the mask's 32 bytes.
//!
//! The BSP is decoded here rather than taken from `sim_collision::WORLD`:
//! the collision world keys its decodes to the runtime bus's memory
//! revision, which a step's memory view does not carry, and asking it with
//! another revision would flush its BSPs on every call.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use sim_collision::bsp::HEADER_WORDS;
use sim_collision::{Bsp, Consts, Fault, GuestRead, layout};
use sim_objects::steps::{self, StructureView};

/// The active structure tag (`[0x4e0348]`).
const ACTIVE_STRUCTURE: u32 = layout::ACTIVE_STRUCTURE;
/// The active structure's index (`i16`, `-1` none).
const BSP_INDEX: u32 = layout::BSP_INDEX;
/// The breakable surfaces' bit table: `32` bytes a structure, from `+1`.
const BREAKABLES: u32 = 0x004e_d280;
/// The globals tag (`matg`; `guest_layout::global::GLOBALS_TAG`).
const GLOBALS: u32 = 0x004e_034c;

/// Structure tag offsets.
mod sbsp {
    /// The collision materials block: count, then the rows' address.
    pub const COLLISION_MATERIALS: u32 = 0x0c;
    pub const COLLISION_MATERIAL: u32 = 0x14;
    /// A collision material's global material index (`i16`, `-1` none).
    pub const GLOBAL_MATERIAL: u32 = 8;
    /// The collision BSP block's element address: the BSP's header.
    pub const COLLISION_BSP: u32 = 0x18;
    /// The vehicle floor and ceiling (0 none).
    pub const VEHICLE_FLOOR: u32 = 0x1c;
    pub const VEHICLE_CEILING: u32 = 0x20;
    /// The leaves block (count, address), 8 bytes a leaf, its cluster an
    /// `i16` at `+0`.
    pub const LEAF_COUNT: u32 = super::layout::STRUCTURE_LEAF_COUNT;
    pub const LEAVES: u32 = super::layout::STRUCTURE_LEAVES;
    pub const LEAF: u32 = 8;
    /// The world bounds: x min, x max, y min, y max, z min, z max.
    pub const BOUNDS: u32 = 0x34;
}

/// The globals' material block (count, address), rows of `0xb4` whose
/// name is the string ID at `+0`.
const GLOBAL_MATERIALS: u32 = 0x150;
const GLOBAL_MATERIAL: u32 = 0xb4;

/// Bounds on the tables read, against a corrupt count.
const MAX_LEAVES: u32 = 1 << 20;
const MAX_MATERIALS: u32 = 1 << 12;

/// The words of the breakable mask lent: 256 surfaces.
pub const MASK_WORDS: usize = 8;

/// What a structure's tables are read under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    collision_epoch: u64,
    map_epoch: u64,
    structure: u32,
    bsp: u32,
    header: [u32; HEADER_WORDS],
}

/// The active structure's tables, read once per [`Key`].
pub struct Tables {
    pub generation: u64,
    pub structure: u32,
    pub bsp: Bsp,
    pub leaf_clusters: Vec<i16>,
    pub materials: Vec<Option<String>>,
    pub world_bounds: ([f32; 3], [f32; 3]),
    pub vehicle_limits: (f32, f32),
}

/// The last key read and its tables, or `None` for a key that was refused.
static LENT: Mutex<Option<(Key, Option<Arc<Tables>>)>> = Mutex::new(None);
/// The last generation given (0 is no promise, so the first is 1).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Guest memory as the collision kernels read it.
pub struct Memory<'a>(pub &'a dyn GuestMemory);

impl GuestRead for Memory<'_> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        self.0.read(addr, dst).map_err(|_| Fault { addr })
    }
}

/// Runs `f` over the active structure in `m`; `false` (and `f` not run)
/// when there is no structure, or its BSP or tables do not read.
pub fn lend(m: &dyn GuestMemory, f: &mut dyn FnMut(&StructureView<'_>)) -> bool {
    lend_with(m, None, f)
}

/// [`lend`] with the level's bodies of water and the game tick.
pub fn lend_with(
    m: &dyn GuestMemory,
    water: Option<(&sim_core::water::Bodies, u32)>,
    f: &mut dyn FnMut(&StructureView<'_>),
) -> bool {
    let g = Memory(m);
    let Some(tables) = tables(&g, || map_name(m)) else {
        return false;
    };
    let mask = breakable_mask(&g);
    f(&StructureView {
        bsp: &tables.bsp,
        memory: &g,
        generation: tables.generation,
        structure: tables.structure,
        leaf_clusters: &tables.leaf_clusters,
        materials: &tables.materials,
        intact: mask.as_ref().map(|m| &m[..]),
        world_bounds: tables.world_bounds,
        vehicle_limits: tables.vehicle_limits,
        water,
    });
    true
}

/// The active structure's tables: the kept ones when the key holds, else
/// read anew, the materials named through the strings of the map `map`
/// names (asked only then).
pub fn tables(g: &impl GuestRead, map: impl FnOnce() -> Option<String>) -> Option<Arc<Tables>> {
    let key = key(g)?;
    let mut lent = LENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, t)) = lent.as_ref()
        && *k == key
    {
        return t.clone();
    }
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let names = map().and_then(|name| steps::map_strings(&name));
    let t = read(g, &key, generation, names.as_deref()).map(Arc::new);
    *lent = Some((key, t.clone()));
    t
}

fn key(g: &impl GuestRead) -> Option<Key> {
    let structure = g.u32(ACTIVE_STRUCTURE).ok().filter(|&s| s != 0)?;
    let bsp = g
        .u32(structure.wrapping_add(sbsp::COLLISION_BSP))
        .ok()
        .filter(|&b| b != 0)?;
    let header = Bsp::read_header(g, bsp).ok()?;
    Some(Key {
        collision_epoch: sim_collision::EPOCH.get(),
        map_epoch: sim_world::map_epoch(),
        structure,
        bsp,
        header,
    })
}

/// Reads the tables of `key`'s structure; `strings` names the global
/// materials (none named without).
fn read(
    g: &impl GuestRead,
    key: &Key,
    generation: u64,
    strings: Option<&[Option<String>]>,
) -> Option<Tables> {
    let s = key.structure;
    let at = |o: u32| s.wrapping_add(o);
    let f = |o: u32| g.u32(at(o)).ok().map(f32::from_bits);
    let bsp = Bsp::decode(g, key.bsp, key.header, &consts(g)?).ok()?;

    let leaves = g
        .u32(at(sbsp::LEAF_COUNT))
        .ok()
        .filter(|&n| n <= MAX_LEAVES)?;
    let leaf_clusters = if leaves == 0 {
        Vec::new()
    } else {
        let first = g.u32(at(sbsp::LEAVES)).ok()?;
        let raw = g.bytes(first, (leaves * sbsp::LEAF) as usize).ok()?;
        raw.chunks_exact(sbsp::LEAF as usize)
            .map(|l| i16::from_le_bytes([l[0], l[1]]))
            .collect()
    };

    let names = global_material_names(g, strings);
    let count = g
        .u32(at(sbsp::COLLISION_MATERIALS))
        .ok()
        .filter(|&n| n <= MAX_MATERIALS)?;
    let materials = if count == 0 {
        Vec::new()
    } else {
        let first = g.u32(at(sbsp::COLLISION_MATERIALS + 4)).ok()?;
        (0..count)
            .map(|i| {
                let global = g
                    .u16(first.wrapping_add(i * sbsp::COLLISION_MATERIAL + sbsp::GLOBAL_MATERIAL))
                    .ok()? as i16;
                names.get(usize::try_from(global).ok()?)?.clone()
            })
            .collect()
    };

    let b: Vec<f32> = (0..6)
        .map(|i| f(sbsp::BOUNDS + 4 * i))
        .collect::<Option<_>>()?;
    Some(Tables {
        generation,
        structure: s,
        bsp,
        leaf_clusters,
        materials,
        world_bounds: ([b[0], b[2], b[4]], [b[1], b[3], b[5]]),
        vehicle_limits: (f(sbsp::VEHICLE_FLOOR)?, f(sbsp::VEHICLE_CEILING)?),
    })
}

/// Each global material's name, by its index in the globals; empty
/// without strings or globals.
fn global_material_names(
    g: &impl GuestRead,
    strings: Option<&[Option<String>]>,
) -> Vec<Option<String>> {
    let (Some(strings), Ok(globals)) = (strings, g.u32(GLOBALS)) else {
        return Vec::new();
    };
    if globals == 0 {
        return Vec::new();
    }
    let (Ok(count), Ok(first)) = (
        g.u32(globals.wrapping_add(GLOBAL_MATERIALS)),
        g.u32(globals.wrapping_add(GLOBAL_MATERIALS + 4)),
    ) else {
        return Vec::new();
    };
    (0..count.min(MAX_MATERIALS))
        .map(|i| {
            let id = g.u32(first.wrapping_add(i * GLOBAL_MATERIAL)).ok()?;
            steps::string_text(strings, id).map(str::to_owned)
        })
        .collect()
}

/// The image's zero word and projection table, the BSP decoder's
/// constants.
fn consts(g: &impl GuestRead) -> Option<Consts> {
    let zero = g.u32(layout::ZERO).ok()?;
    let b = g.bytes(layout::PROJECTION, 36).ok()?;
    Some(Consts {
        zero,
        projection: std::array::from_fn(|row| {
            std::array::from_fn(|k| {
                i16::from_le_bytes([b[6 * row + 2 * k], b[6 * row + 2 * k + 1]])
            })
        }),
    })
}

/// The active structure's breakable mask (bit set: the surface stands);
/// `None` with no table or no active structure index.
pub fn breakable_mask(g: &impl GuestRead) -> Option<[u32; MASK_WORDS]> {
    let index = g.u16(BSP_INDEX).ok()? as i16;
    let table = g.u32(BREAKABLES).ok().filter(|&t| t != 0)?;
    if index < 0 {
        return None;
    }
    let base = table.wrapping_add((index as u32) << 5).wrapping_add(1);
    let mut raw = [0u8; 4 * MASK_WORDS];
    g.read(base, &mut raw).ok()?;
    Some(std::array::from_fn(|i| {
        u32::from_le_bytes(raw[4 * i..4 * i + 4].try_into().unwrap())
    }))
}

/// The loaded map's name (the cache header's), `None` before a map.
fn map_name(m: &dyn GuestMemory) -> Option<String> {
    let mut b = [0u8; 32];
    m.read(guest_layout::global::CACHE_MAP_NAME.base, &mut b)
        .ok()?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    (end > 0).then(|| String::from_utf8_lossy(&b[..end]).into_owned())
}

/// The loaded map's string IDs by their text, kept for the map epoch and
/// map name they were read under; `None` for a map whose strings do not
/// read.
type StringIds = Option<Arc<HashMap<String, u32>>>;
static STRING_IDS: Mutex<Option<(u64, String, StringIds)>> = Mutex::new(None);

/// The string ID whose text is `text` in the loaded map (a marker's name,
/// as a registered step asks for it): `None` when the map's strings cannot
/// be read (no map, or no reader registered: `steps::register_map_strings`),
/// `Some(None)` when the map holds no such string. An ID is its index with
/// the text's length in the high byte (`steps::string_text`). The strings
/// are read once per map.
pub fn string_id(m: &dyn GuestMemory, text: &str) -> Option<Option<u32>> {
    let name = map_name(m)?;
    let epoch = sim_world::map_epoch();
    let mut kept = STRING_IDS.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(&*kept, Some((e, n, _)) if *e == epoch && *n == name) {
        let ids = steps::map_strings(&name).map(|strings| {
            let ids = strings.iter().enumerate().filter_map(|(i, s)| {
                let s = s.as_ref()?;
                let len = u8::try_from(s.len()).ok()?;
                (i < 1 << 24).then(|| (s.clone(), (u32::from(len) << 24) | i as u32))
            });
            Arc::new(ids.collect::<HashMap<_, _>>())
        });
        *kept = Some((epoch, name, ids));
    }
    let ids = kept.as_ref()?.2.as_ref()?;
    Some(ids.get(text).copied())
}

/// The index among the loaded globals' materials (`[0x4e034c]`, `+0x150`
/// rows of `0xb4`, the name's string ID at `+0`) of the material named
/// `text`, as a registered step names a surface: `None` when the map's
/// strings or the globals cannot be read, `Some(None)` when no material
/// has the name.
pub fn global_material_index(m: &dyn GuestMemory, text: &str) -> Option<Option<u16>> {
    let id = string_id(m, text)?;
    let g = Memory(m);
    let globals = g.u32(GLOBALS).ok().filter(|&a| a != 0)?;
    let count = g.u32(globals.wrapping_add(GLOBAL_MATERIALS)).ok()?.min(MAX_MATERIALS);
    let first = g.u32(globals.wrapping_add(GLOBAL_MATERIALS + 4)).ok()?;
    let Some(id) = id else {
        return Some(None);
    };
    for i in 0..count {
        if g.u32(first.wrapping_add(i * GLOBAL_MATERIAL)).ok()? == id {
            return Some(u16::try_from(i).ok());
        }
    }
    Some(None)
}

#[cfg(test)]
#[path = "step_structure_tests.rs"]
mod tests;
