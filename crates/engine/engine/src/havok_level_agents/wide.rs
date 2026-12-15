//! The level agents on a wide map (docs/engine/wide-geometry.md, "Physics
//! keys"; docs/engine/sim-havok/havok-level-agents.md, "On a wide map").
//!
//! A wide structure's guest collision BSP is empty and its MOPP keys its
//! collidables as type 7, so the agents answer the level shape's two
//! entries themselves from the installed level's [`StructureGeo`]:
//!
//! | Retail | On a wide map |
//! |---|---|
//! | the box query `[tree]->vt[+0x30]` = `0x1eea50`: the MOPP walk `0x2df640` (entry F over the program `[tree + 0x10]`), the key pass `0x1eece0`, the loop over type 2 keys | [`query`]: the walk over the decoded program (`Tree::query_box`), the array grown as entry F grows it; the keys [`keeps`] keeps, in order; then the live faces under the box. No type 2 key is kept, so the loop has nothing to do |
//! | the child getter `[container]->vt[+0x34]` = `0x1ef950` for a type 7 key | [`polygon`]: the collidable's ring and material through `structure::build_live_bits` |
//!
//! Neither calls the guest but for the array's regrowth (`0x2d91d0`, the
//! memory system's virtuals). A type 6 key's child goes to the getter,
//! which the hooks answer in Rust. On a retail map, or when the shape is
//! not the level's, both are the guest calls they always were.

use std::sync::{Arc, Mutex};

use guest_layout::entry::{Cx, EntryError, FpEffect};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_collision::live_faces::{self, Lookup};
use sim_collision::mopp::{Corners, Header, Source, Tree};
use sim_collision::wide_level::{self, StructureGeo, physics};
use sim_collision::{Fault, GuestRead};
use sim_havok::mem::Journal;
use sim_havok::structure::{EMPTY_VTABLE, build_live_bits};

use super::children::{self, Frame, GuestWords};
use crate::havok_shell::X87_CONTROL;

/// The level shape's box query, `vt[+0x30]` of the level vtable.
pub const BOX_QUERY: u32 = 0x001e_ea50;
/// The level shape's child getter, `vt[+0x34]` of the level vtable.
pub const LEVEL_CHILD: u32 = 0x001e_f950;
/// The MOPP program's code object in the level shape (`0x2df640` reads it).
const CODE: u32 = 0x10;
const SIZE: u32 = 4;
const CAPACITY: u32 = 8;
const CAPACITY_MASK: u32 = 0x3fff_ffff;

type R<T> = Result<T, MemFault>;

#[cfg(test)]
thread_local! {
    /// The level a test stands on, in place of the installed one.
    pub(crate) static TEST_LEVEL: std::cell::RefCell<Option<Arc<StructureGeo>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn test_level() -> Option<Arc<StructureGeo>> {
    TEST_LEVEL.with(|l| l.borrow().clone())
}

#[cfg(not(test))]
fn test_level() -> Option<Arc<StructureGeo>> {
    None
}

/// The installed level's collidables: some on a wide map, none on a
/// retail one.
pub fn level() -> Option<Arc<StructureGeo>> {
    test_level().or_else(wide_level::structure_geo)
}

/// Whether `this`'s `vt[slot]` is `target`.
fn is(m: &dyn GuestMemory, this: u32, slot: u32, target: u32) -> R<bool> {
    Ok(m.u32(m.u32(this)?.wrapping_add(slot))? == target)
}

/// Whether the level's filter keeps `key` on a wide map: a type 7 key
/// naming a collidable with a polygon, or a live face still published. A
/// stale live key is dropped as on any map; any other key is dropped as a
/// gap (`sim_collision_bridge::mopp::wide_keys::keeps`, which the hooked
/// pass uses, answers the same).
pub fn keeps(geo: &StructureGeo, key: u32) -> bool {
    match physics::key_type(key) {
        physics::KEY_TYPE if geo.polygon(key).is_some() => true,
        physics::KEY_TYPE => logging::gap!(
            false,
            "physics.level_agents: wide key {key:#010x} names no collidable with a polygon (the level has {}); dropped",
            geo.len()
        ),
        live_faces::KEY_TYPE => matches!(live_faces::face(key), Lookup::Live(_)),
        kind => logging::gap!(
            false,
            "physics.level_agents: level key {key:#010x} of type {kind} on a wide map, whose guest collision is empty; dropped"
        ),
    }
}

/// The guest's bytes, for the MOPP reader.
struct Bytes<'a>(&'a dyn GuestMemory);

impl GuestRead for Bytes<'_> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        GuestMemory::read(self.0, addr, dst).map_err(|_| Fault { addr })
    }
}

/// The level's program, decoded once per installed level and code object.
struct Held {
    geo: Arc<StructureGeo>,
    code: u32,
    header: Header,
    tree: Arc<Tree>,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

/// The decoded program at `code`: the held one while the level, the code
/// object and its header are the same (a loaded map's program is never
/// written), else read and decoded.
fn program(m: &dyn GuestMemory, geo: &Arc<StructureGeo>, code: u32) -> Result<Arc<Tree>, sim_collision::Bail> {
    let bytes = Bytes(m);
    let header = Header::read(&bytes, code)?;
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.as_ref() {
        if Arc::ptr_eq(&h.geo, geo) && h.code == code && h.header == header {
            return Ok(Arc::clone(&h.tree));
        }
    }
    let (header, source) = Source::read(&bytes, code)?;
    let tree = Arc::new(Tree::decode(code, source));
    *held = Some(Held { geo: Arc::clone(geo), code, header, tree: Arc::clone(&tree) });
    Ok(tree)
}

fn vec3(m: &dyn GuestMemory, at: u32) -> R<[u32; 3]> {
    Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?])
}

/// What the walk found for the box: its keys and the x87 flags the
/// conversions raised. None is a gap, answered with no keys.
type Walk = Option<(Vec<u32>, u16)>;

/// `keys` appended to `array` (`{data, size, capacity}`) as entry F's
/// leaves append them: the array grown (`0x2d91d0`) each time its size
/// reaches its capacity, then the keys stored and the size moved.
async fn append(cx: &Cx, f: Frame, array: u32, keys: &[u32]) -> Result<(), EntryError> {
    let mut rest = keys;
    while !rest.is_empty() {
        let (size, capacity) = cx.read(|m| -> R<(u32, u32)> {
            Ok((m.u32(array.wrapping_add(SIZE))?, m.u32(array.wrapping_add(CAPACITY))? & CAPACITY_MASK))
        })?;
        if size == capacity {
            children::grow(cx, f, array, 4).await?;
            continue;
        }
        let room = capacity.wrapping_sub(size) as usize;
        let (now, later) = rest.split_at(room.min(rest.len()));
        cx.write(|m| -> R<()> {
            let data = m.u32(array)?;
            for (i, &key) in now.iter().enumerate() {
                m.set_u32(data.wrapping_add(size.wrapping_add(i as u32).wrapping_mul(4)), key)?;
            }
            m.set_u32(array.wrapping_add(SIZE), size.wrapping_add(now.len() as u32))
        })?;
        rest = later;
    }
    Ok(())
}

/// The level's box query `0x1eea50` for `aabb` into `array`, on a wide
/// map whose collidables are `geo`.
async fn box_query(cx: &Cx, f: Frame, geo: &Arc<StructureGeo>, tree: u32, aabb: u32, array: u32) -> Result<(), EntryError> {
    let (walk, min, max) = cx.read(|m| -> R<(Walk, [u32; 3], [u32; 3])> {
        let code = m.u32(tree.wrapping_add(CODE))?;
        let (min, max) = (vec3(m, aabb)?, vec3(m, aabb.wrapping_add(0x10))?);
        let walk = program(m, geo, code).and_then(|program| {
            let source = program.source();
            let (corners, flags) = Corners::convert_guest(min, max, source.origin, source.scale, X87_CONTROL)?;
            Ok((program.query_box(&corners, usize::MAX)?.keys, flags))
        });
        let walk = match walk {
            Ok(w) => Some(w),
            Err(e) => logging::gap!(None, "physics.level_agents: the wide level's MOPP walk of {code:#x} refused the box ({e:?}); no keys"),
        };
        Ok((walk, min, max))
    })?;
    let Some((keys, flags)) = walk else {
        return Ok(());
    };
    if flags & 0x3f != 0 {
        cx.fp(FpEffect { mxcsr: None, x87_status: Some((!0, flags & 0x3f)) });
    }
    // Entry F: every key the walk reaches.
    append(cx, f, array, &keys).await?;
    // The key pass, over the whole array: each key the filter drops shifted
    // out in place (`0x1eed03`), the words past the new size left as the
    // shifts leave them.
    cx.write(|m| -> R<()> {
        let data = m.u32(array)?;
        let size = m.u32(array.wrapping_add(SIZE))?;
        let mut v = (0..size).map(|i| m.u32(data.wrapping_add(i.wrapping_mul(4)))).collect::<R<Vec<u32>>>()?;
        let (mut i, mut n) = (0usize, v.len());
        while i < n {
            if keeps(geo, v[i]) {
                i += 1;
            } else {
                n -= 1;
                v.copy_within(i + 1..n + 1, i);
            }
        }
        if n != v.len() {
            for (k, &key) in v.iter().enumerate() {
                m.set_u32(data.wrapping_add((k as u32).wrapping_mul(4)), key)?;
            }
            m.set_u32(array.wrapping_add(SIZE), n as u32)?;
        }
        Ok(())
    })?;
    // Then the live faces under the box.
    let mut live = Vec::new();
    if live_faces::any() {
        let f32s = |v: [u32; 3]| v.map(f32::from_bits);
        live_faces::overlapping(f32s(min), f32s(max), &mut live);
    }
    append(cx, f, array, &live).await
}

/// `[tree]->vt[+0x30](aabb, array)`: on a wide map, when the tree is the
/// level's, the box query here; otherwise the guest call.
pub async fn query(cx: &Cx, f: Frame, tree: u32, aabb: u32, array: u32) -> Result<(), EntryError> {
    if let Some(geo) = level() {
        if cx.read(|m| is(m, tree, 0x30, BOX_QUERY))? {
            return box_query(cx, f, &geo, tree, aabb, array).await;
        }
    }
    children::vcall(cx, f, tree, 0x30, &[aabb, array]).await?;
    Ok(())
}

/// The empty shape a key with no polygon gets: references 1, `+8` 0, the
/// vtable.
fn empty(m: &mut dyn GuestMemory, buffer: u32) -> R<()> {
    m.set_u16(buffer.wrapping_add(6), 1)?;
    m.set_u32(buffer.wrapping_add(8), 0)?;
    m.set_u32(buffer, EMPTY_VTABLE)
}

/// The child getter `0x1ef950` for the type 7 `key` into `buffer`: the
/// collidable's polygon as `structure::build_live_bits` writes it (flag 1,
/// owner -1, the key as the surface word, no tail, the collidable's
/// material and ring). A key naming no polygon, or a polygon the builder
/// refuses, is the empty shape, a gap. The shape is the buffer (0 for a
/// null buffer, which gets nothing).
pub fn polygon(m: &mut dyn GuestMemory, geo: &StructureGeo, key: u32, buffer: u32) -> R<u32> {
    if buffer == 0 {
        return Ok(0);
    }
    let Some((ring, material)) = geo.polygon(key) else {
        logging::gap!((), "physics.level_agents: the level child of wide key {key:#010x}, which names no collidable with a polygon: the empty shape");
        empty(m, buffer)?;
        return Ok(buffer);
    };
    let writes = {
        let words = GuestWords(&*m);
        let mut j = Journal::new(&words);
        build_live_bits(&mut j, buffer, key, ring.iter().copied(), material).ok().map(|_| j.finish())
    };
    match writes {
        Some(writes) => {
            for (at, w) in writes {
                m.set_u32(at, w)?;
            }
        }
        None => {
            logging::gap!(
                (),
                "physics.level_agents: wide key {key:#010x}: the builder refuses its polygon of {} points; the empty shape",
                ring.len()
            );
            empty(m, buffer)?;
        }
    }
    Ok(buffer)
}

/// `[container]->vt[+0x34](key, buffer)`: on a wide map, for a type 7 key
/// of the level's container, the polygon here; otherwise the guest call.
pub async fn child_shape(cx: &Cx, f: Frame, container: u32, key: u32, buffer: u32) -> Result<u32, EntryError> {
    if physics::key_type(key) == physics::KEY_TYPE {
        if let Some(geo) = level() {
            if cx.read(|m| is(m, container, 0x34, LEVEL_CHILD))? {
                return Ok(cx.write(|m| polygon(m, &geo, key, buffer))?);
            }
        }
    }
    children::vcall(cx, f, container, 0x34, &[key, buffer]).await
}

#[cfg(test)]
mod tests;
