//! Read object identity, node transforms and lighting for the view.
//! See docs/engine/native-render/objects/native-objects.md.
//!
//! Research points (Code, `h2 disasm`):
//!
//! - The object array header `H = [0x004e0300]`; a handle's header is
//!   `[H+0x44] + 0xc · (handle & 0xffff)`, live when its slot is below the
//!   high-water mark `[H+0x38]` and its `u16` salt equals `handle >> 16`;
//!   the body is the header's `+8`.
//! - Body `+0` the definition tag datum, `+0x30` / `+0x3c` the world
//!   bounding sphere.
//! - Body `+0x114` (`u16` size in bytes) and `+0x116` (`i16` offset from
//!   the body): the node-matrix block `object_new` `0x000b7b40` reserves at
//!   `0x000b800b` through `0x000bc380`, `0x34` bytes a node
//!   ([`frame_scene::NodeMatrix`]); `0x000bdf90` reads the root node
//!   through `[body+0x116]`.
//! - A render record (`0x004ba138 + 0x20 · index`, filled by `0x0002cbf0`)
//!   does not hold the object handle. Its `+4` is the render model (mode)
//!   tag datum, `-1` for the structure BSP: `0x0003d4f0` stores it at the
//!   per-object render state's `+0x5c + 4i`, and `0x00133f70` hands it to
//!   `0x0002cbf0` as its second stack argument. Its `+0x10` is the object's
//!   lighting, a pointer to `+0x44` of the object's record in the
//!   render-state cache (`0x0004b5d0`: `lea ebx, [record + 0x44]`, stored at
//!   the state's `+0x48 + 4i`; the fifth stack argument of the call at
//!   `0x001341d0`), or 0 when the object has none.
//! - The render-state cache: a datum array at `[0x00509434]` (data `+0x44`,
//!   high water `+0x38`, as `0x0016b840` allocates it) of `0x100`-byte
//!   records; a record's `+4` is its owner's object handle, and the owner's
//!   body `+0xcc` holds the record's handle (`0x0003ddd0` checks
//!   `[data + 0x100 · (body[+0xcc] & 0xffff) + 4] == handle`). So an object
//!   geometry record names its object through `+0x10`, `-0x44`, `+4`, and
//!   the owner's `+0xcc` confirms it (`record_owner`).
//! - The object lookup `0x000badc0`: slot `handle & 0xffff` below `[H+0x38]`,
//!   header `[H+0x24] · slot + [H+0x44]` (`0x0003ddd0` indexes the same
//!   array with a fixed `0xc`), salt non-zero and equal to `handle >> 16`.

use crate::GuestRead;
#[cfg(feature = "simulation-readers")]
use frame_scene::{NODE_MATRIX_SIZE, NodeMatrix};
#[cfg(feature = "simulation-readers")]
use crate::layout::object_lighting::{Defaults, DefaultsRead, Lighting, LightingRead};
use crate::layout::object_nodes::{RECORD_IMPLEMENTATION, RECORD_KEY, Row, node_rows, record_implementation};
use crate::layout::skip::{GeometryItem, RENDER_RECORD_SIZE, RENDER_RECORDS};

pub const OBJECTS: u32 = 0x004e_0300;
const ARRAY_HIGH_WATER: u32 = 0x38;
const ARRAY_DATA: u32 = 0x44;
pub const BODY_DEFINITION: u32 = 0;
pub const BODY_SPHERE: u32 = 0x30;
pub const BODY_SPHERE_RADIUS: u32 = 0x3c;
pub const BODY_NODES_SIZE: u32 = 0x114;
pub const BODY_NODES_OFFSET: u32 = 0x116;
/// A render record with a visible-subpart mask.
pub const RECORD_SUBPARTS: u32 = 1 << 6;
pub use crate::layout::object_nodes::RECORD_MODEL;
/// A render record's lighting: `+0x44` of a render-state cache record, or 0.
pub const RECORD_LIGHTING: u32 = 0x10;
/// The render-state cache's datum array pointer.
pub const RENDER_STATE_CACHE: u32 = 0x0050_9434;
pub const CACHE_RECORD_SIZE: u32 = 0x100;
/// A cache record's owner object handle.
pub const CACHE_OWNER: u32 = 4;
/// Where in a cache record a render record's lighting pointer points.
pub const CACHE_LIGHTING: u32 = 0x44;
/// An object body's render-state cache handle (`-1`: none).
pub const BODY_RENDER_STATE: u32 = 0xcc;
/// Nodes read at most per object (the game's models stay far below).
pub const MAX_NODES: usize = 256;

/// The body of the live object `handle`, if any, from the sim's pool.
#[cfg(feature = "simulation-readers")]
pub fn body(mem: &dyn GuestRead, handle: u32) -> Option<u32> {
    crate::guest::with_object(mem, handle, |_, view| Some(view.body().addr))
}

/// The creature object type (header `+3`), whose object shadow takes the
/// ground-shadow branch `0x00032ce0`.
pub const CREATURE: u8 = 12;

/// The type byte (header `+3`) of the live object `handle`, if any.
#[cfg(feature = "simulation-readers")]
pub fn kind(mem: &dyn GuestRead, handle: u32) -> Option<u8> {
    crate::guest::with_objects(mem, |pool| {
        sim_state::object(pool, sim_state::ObjectId(handle)).ok()?.and_then(|v| v.kind_byte().ok())
    })
}

/// Most object slots `object_meets_sphere` walks; past it the answer is
/// yes.
pub const MAX_SLOTS: u32 = 1 << 13;

/// Whether a live object's world bounding sphere (body `+0x30`, `+0x3c`)
/// meets the sphere (`centre`, `radius`). A light whose sphere meets one
/// keeps its D3D passes: they light the object, which the native lights
/// do not yet. Every live object with a body counts. Conservative: a
/// sphere or slot that cannot be read, or an object past [`MAX_SLOTS`],
/// answers yes; no object pool answers no.
#[cfg(feature = "simulation-readers")]
pub fn object_meets_sphere(mem: &dyn GuestRead, centre: [f32; 3], radius: f32) -> bool {
    crate::guest::with_objects(mem, |pool| {
        let Ok(objects) = sim_state::objects(pool) else { return true };
        for view in objects {
            let Ok(view) = view else { return true };
            if u32::from(view.id().index()) >= MAX_SLOTS {
                return true;
            }
            if view.body().addr == 0 {
                continue;
            }
            let Ok(sphere) = view.bounding_sphere() else { return true };
            if spheres_meet((sphere.center, sphere.radius), (centre, radius)) {
                return true;
            }
        }
        false
    })
}

/// Whether two spheres share a point; anything not finite meets.
pub fn spheres_meet(a: ([f32; 3], f32), b: ([f32; 3], f32)) -> bool {
    // Checked before any `max`, which would turn a NaN radius into 0.
    let finite = a.0.iter().chain(&b.0).chain([&a.1, &b.1]).all(|x| x.is_finite());
    if !finite {
        return true;
    }
    let d2: f32 = (0..3).map(|k| (a.0[k] - b.0[k]) * (a.0[k] - b.0[k])).sum();
    let reach = a.1.max(0.0) + b.1.max(0.0);
    !(d2.is_finite() && reach.is_finite()) || d2 <= reach * reach
}


/// The item key and the object frame are the scene's types
/// ([`frame_scene::ItemKey`], [`frame_scene::ObjectFrame`]); this module
/// reads them.
pub use frame_scene::{ItemKey, ObjectFrame};

/// The key of geometry item `item`, `None` when its record, key or
/// implementation word does not read.
pub fn item_key(mem: &dyn GuestRead, item: u32) -> Option<ItemKey> {
    let record = GeometryItem::read(mem, item)?.record;
    let at = RENDER_RECORDS + RENDER_RECORD_SIZE * u32::from(record);
    let key = mem.read_u32(at + RECORD_KEY)?;
    let word = mem.read_u32(at + RECORD_IMPLEMENTATION)?;
    Some(ItemKey {
        record,
        shader: mem.read_u32(item + 8)?,
        section: ((key >> 9) & 0x1ff) as u16,
        part: (key & 0xf) as u8,
        implementation: record_implementation(word),
    })
}

/// The node rows render record `record`'s draw uploads at `c[50..]`
/// ([`crate::layout::object_nodes::node_rows`]); an error when they do not read or
/// the draw would upload none (then a program would read another draw's).
pub fn record_rows(mem: &dyn GuestRead, record: u16) -> Result<Vec<Row>, String> {
    let at = RENDER_RECORDS + RENDER_RECORD_SIZE * u32::from(record);
    node_rows(mem, at).map_err(|e| format!("record {record}: {e}"))
}

/// The lighting of the live object `handle` whose render-state cache
/// handle (body `+0xcc`) is `state`: `+0x44` of the cache record it names,
/// when that record is still its own (`[record + 4] == handle`, as
/// `0x0003ddd0` checks).
pub fn object_lighting(mem: &dyn GuestRead, handle: u32, state: u32) -> Option<u32> {
    if state == u32::MAX {
        return None;
    }
    let cache = mem.read_u32(RENDER_STATE_CACHE)?;
    if cache == 0 {
        return None;
    }
    let index = state & 0xffff;
    if index >= mem.read_u32(cache.checked_add(ARRAY_HIGH_WATER)?)? {
        return None;
    }
    let record = mem.read_u32(cache.checked_add(ARRAY_DATA)?)?.checked_add(CACHE_RECORD_SIZE * index)?;
    (mem.read_u32(record.checked_add(CACHE_OWNER)?)? == handle).then_some(record.checked_add(CACHE_LIGHTING)?)
}

/// The render-state cache handle of the live object `handle`.
#[cfg(feature = "simulation-readers")]
pub fn render_state(mem: &dyn GuestRead, handle: u32) -> Option<u32> {
    crate::guest::with_object(mem, handle, |m, v| v.body().render_state(m).ok())
}

/// The definition datum of the live object `handle`.
#[cfg(feature = "simulation-readers")]
pub fn definition(mem: &dyn GuestRead, handle: u32) -> Option<u32> {
    crate::guest::with_object(mem, handle, |_, v| v.definition().ok().map(|d| d.raw()))
}

/// The definition datum of every live object with a body, in slot order,
/// from the sim's pool; empty when no object pool reads. An object whose
/// definition does not read is left out.
#[cfg(feature = "simulation-readers")]
pub fn live_definitions(mem: &dyn GuestRead) -> Vec<u32> {
    crate::guest::with_objects(mem, |pool| {
        let Ok(objects) = sim_state::objects(pool) else { return Vec::new() };
        objects
            .filter_map(|view| {
                let view = view.ok()?;
                (view.body().addr != 0).then_some(())?;
                view.definition().ok().map(|d| d.raw())
            })
            .collect()
    })
}

/// Reads object `handle`: its definition, its node matrices (`None` when
/// the block is empty, misaligned, too long or not finite), its sphere,
/// and a copy of its lighting.
#[cfg(feature = "simulation-readers")]
pub fn read_object(mem: &dyn GuestRead, handle: u32) -> Option<ObjectFrame> {
    let state = crate::guest::with_object(mem, handle, |m, v| v.body().render_state(m).ok())?;
    let mut frame = read_object_unlit(mem, handle)?;
    frame.lighting = object_lighting(mem, handle, state).and_then(|at| Lighting::read(mem, at));
    Some(frame)
}

/// [`read_object`] without its lighting (`lighting` `None`), for a caller
/// that holds the object's lighting record itself
/// (`render_bridge::native_scene_lists`'s frame path): the render-state
/// cache is not read.
#[cfg(feature = "simulation-readers")]
pub fn read_object_unlit(mem: &dyn GuestRead, handle: u32) -> Option<ObjectFrame> {
    let (definition, nodes, sphere) = crate::guest::with_object(mem, handle, |m, v| {
        let sphere = v.bounding_sphere().ok()?;
        Some((v.definition().ok()?.raw(), read_nodes(m, v.body())?, (sphere.center, sphere.radius)))
    })?;
    Some(ObjectFrame {
        handle,
        definition,
        nodes,
        sphere,
        lighting: None,
        defaults: Defaults::read(mem),
    })
}

/// A body's node matrices, as [`read_object`] takes them.
#[cfg(feature = "simulation-readers")]
pub(super) fn read_nodes(m: &dyn guest_layout::Mem, body: guest_layout::Object) -> Option<Vec<NodeMatrix>> {
    let size = usize::from(body.nodes_size(m).ok()?);
    let offset = body.nodes_offset(m).ok()?;
    if size == 0 || size % NODE_MATRIX_SIZE != 0 || size / NODE_MATRIX_SIZE > MAX_NODES || offset < 0 {
        return None;
    }
    let base = body.addr.checked_add(offset as u32)?;
    base.checked_add(size as u32 - 1)?;
    let mut nodes = Vec::with_capacity(size / NODE_MATRIX_SIZE);
    for n in 0..size / NODE_MATRIX_SIZE {
        let at = base + (n * NODE_MATRIX_SIZE) as u32;
        let w = guest_layout::Off::<[f32; 13]>::new(0).read(m, at).ok()?;
        let m = NodeMatrix::from_words(&w);
        if !m.is_finite() {
            return None;
        }
        nodes.push(m);
    }
    Some(nodes)
}

/// What a render record draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOwner {
    /// The structure BSP (model datum `-1`).
    World,
    /// An object's geometry, by the owner's handle.
    Object(u32),
    /// An object's geometry whose owner does not resolve: no lighting
    /// pointer, one outside the render-state cache, or an owner that is not
    /// live or whose cache handle names another record. Left to D3D.
    Unresolved,
}

/// What render record `record` draws; `None` when it cannot be read.
#[cfg(feature = "simulation-readers")]
pub fn record_owner(mem: &dyn GuestRead, record: u16) -> Option<RecordOwner> {
    let at = RENDER_RECORDS + RENDER_RECORD_SIZE * u32::from(record);
    if mem.read_u32(at + RECORD_MODEL)? == u32::MAX {
        return Some(RecordOwner::World);
    }
    let lighting = mem.read_u32(at + RECORD_LIGHTING)?;
    Some(lighting_owner(mem, lighting).map_or(RecordOwner::Unresolved, RecordOwner::Object))
}

/// The live object whose render-state cache record holds `lighting` (a
/// pointer to the record's `+0x44`), confirmed by the owner's body `+0xcc`
/// naming that record.
#[cfg(feature = "simulation-readers")]
pub fn lighting_owner(mem: &dyn GuestRead, lighting: u32) -> Option<u32> {
    let (index, owner) = cache_record(mem, lighting)?;
    let state = render_state(mem, owner)?;
    (state != u32::MAX && state & 0xffff == index).then_some(owner)
}

/// The owner handle of the render-state cache record that `lighting` (a
/// pointer to the record's `+0x44`) points into, without asking the
/// owner's body to name the record back. A record the first person's
/// private setup built holds the lighting its own pass refreshed for the
/// view model's owner, which the guest's bodies never name
/// (`native_scene_lists::setup::sections` checks the record's owner
/// when it builds the record).
pub fn cache_owner(mem: &dyn GuestRead, lighting: u32) -> Option<u32> {
    cache_record(mem, lighting).map(|(_, owner)| owner)
}

/// The cache record index and owner `lighting` points into.
fn cache_record(mem: &dyn GuestRead, lighting: u32) -> Option<(u32, u32)> {
    let record = lighting.checked_sub(CACHE_LIGHTING)?;
    let cache = mem.read_u32(RENDER_STATE_CACHE)?;
    if cache == 0 {
        return None;
    }
    let offset = record.checked_sub(mem.read_u32(cache + ARRAY_DATA)?)?;
    if offset % CACHE_RECORD_SIZE != 0 {
        return None;
    }
    let index = offset / CACHE_RECORD_SIZE;
    if index >= mem.read_u32(cache + ARRAY_HIGH_WATER)? {
        return None;
    }
    Some((index, mem.read_u32(record + CACHE_OWNER)?))
}

#[cfg(all(test, feature = "simulation-readers"))]
mod tests {
    use super::*;
    use crate::layout::skip::{GEOMETRY_BUILD, ITEM_SIZE};
    use crate::testing::{ARRAY, BODIES, CACHE, CACHE_DATA, HEADERS, Mem, lighting, object, record};

    /// The type byte is the header's `+3`; a stale salt or no object
    /// reads none.
    #[test]
    fn an_objects_kind_is_its_header_type_byte() {
        let mut m = Mem::default();
        let handle = object(&mut m, 2, 0xe100_0001, 1);
        assert_eq!(kind(&m, handle), Some(1));
        m.w(HEADERS + 0xc * 2, (handle >> 16) | u32::from(CREATURE) << 24);
        assert_eq!(kind(&m, handle), Some(CREATURE));
        assert_eq!(kind(&m, handle ^ 0x0001_0000), None, "a stale salt");
        assert_eq!(kind(&m, u32::MAX), None);
    }

    const ITEMS: u32 = 0x0060_0000;

    /// Item `i` of render record `record`, lit by `lighting` (`None`: the
    /// BSP's).
    fn item(m: &mut Mem, i: u32, record: u32, lighting: Option<u32>, shader: u32) {
        let a = ITEMS + ITEM_SIZE * i;
        m.w(a, GEOMETRY_BUILD);
        m.w(a + 8, shader);
        m.w(a + 0xc, record << 8 | 2);
        self::record(m, record, lighting);
    }

    /// Items: a BSP part, two parts of object A (shaders
    /// 0x10 and 0x11), a part of object B, a part of a dead handle.
    fn scene() -> (Mem, u32, u32) {
        let mut m = Mem::default();
        let a = object(&mut m, 1, 0xe000_0100, 3);
        let b = object(&mut m, 2, 0xe000_0200, 1);
        item(&mut m, 0, 1, None, 0x10);
        item(&mut m, 1, 2, Some(lighting(8)), 0x10);
        item(&mut m, 2, 3, Some(lighting(8)), 0x11);
        item(&mut m, 3, 4, Some(lighting(9)), 0x10);
        // Cache record 3 names a handle with no live object.
        m.w(CACHE_DATA + CACHE_RECORD_SIZE * 3 + CACHE_OWNER, 0x1234_0003);
        item(&mut m, 4, 5, Some(lighting(3)), 0x10);
        (m, a, b)
    }

    #[test]
    fn a_light_sphere_meets_live_objects_only() {
        let mut m = Mem::default();
        object(&mut m, 1, 0xe000_0100, 1);
        object(&mut m, 2, 0xe000_0200, 1);
        m.w(ARRAY + 0x38, 4);
        m.w(HEADERS, 0); // slot 0 free
        m.w(HEADERS + 0xc * 3, 0); // slot 3 free
        // Object 1 at (1, 2, 3) r 0.5; object 2 moved to (20, 0, 0) r 1.
        for (k, v) in [20.0f32, 0.0, 0.0, 1.0].into_iter().enumerate() {
            m.f(BODIES + 0x2000 + 0x30 + 4 * k as u32, v);
        }
        assert!(object_meets_sphere(&m, [1.0, 2.0, 5.0], 1.5), "touches object 1");
        assert!(!object_meets_sphere(&m, [1.0, 2.0, 5.0], 1.4));
        assert!(object_meets_sphere(&m, [17.0, 0.0, 0.0], 2.0), "touches object 2");
        assert!(!object_meets_sphere(&m, [10.0, 0.0, 0.0], 2.0));
        // A free slot's stale body is not an object.
        m.w(HEADERS + 8, BODIES + 0x2000);
        assert!(!object_meets_sphere(&m, [10.0, 0.0, 0.0], 2.0));
        // Past the high-water mark: not walked.
        m.w(ARRAY + 0x38, 2);
        assert!(!object_meets_sphere(&m, [17.0, 0.0, 0.0], 2.0));
        // Unreadable or not finite: yes.
        m.w(ARRAY + 0x38, 4);
        m.f(BODIES + 0x2000 + 0x3c, f32::NAN);
        assert!(object_meets_sphere(&m, [-50.0, 0.0, 0.0], 1.0));
        m.f(BODIES + 0x2000 + 0x3c, 1.0);
        assert!(!object_meets_sphere(&m, [-50.0, 0.0, 0.0], 1.0));
        m.w(ARRAY + 0x38, 5);
        m.w(crate::testing::BITMAP, m.read_u32(crate::testing::BITMAP).unwrap() | 1 << 4);
        assert!(object_meets_sphere(&m, [-50.0, 0.0, 0.0], 1.0), "slot 4 unreadable");
        m.w(ARRAY + 0x38, MAX_SLOTS + 1);
        assert!(object_meets_sphere(&m, [-50.0, 0.0, 0.0], 1.0), "too many slots");
        // No array: no objects.
        m.w(OBJECTS, 0);
        assert!(!object_meets_sphere(&m, [1.0, 2.0, 3.0], 1.0));
    }

    #[test]
    fn handles_find_their_bodies_and_stale_ones_do_not() {
        let (m, a, _) = scene();
        assert_eq!(body(&m, a), Some(BODIES + 0x1000));
        assert_eq!(body(&m, a ^ 0x0001_0000), None, "salt");
        assert_eq!(body(&m, 0x8040_0040), None, "past the high-water mark");
        assert_eq!(body(&m, u32::MAX), None);
    }

    #[test]
    fn a_record_names_its_object_through_the_render_state_cache() {
        let (mut m, a, b) = scene();
        assert_eq!(record_owner(&m, 1), Some(RecordOwner::World), "model -1: the BSP");
        assert_eq!(record_owner(&m, 2), Some(RecordOwner::Object(a)));
        assert_eq!(record_owner(&m, 4), Some(RecordOwner::Object(b)));
        // The model datum is not a handle: a record whose model datum
        // happens to equal a live handle still resolves by its lighting.
        m.w(RENDER_RECORDS + 0x20 * 4 + RECORD_MODEL, a);
        assert_eq!(record_owner(&m, 4), Some(RecordOwner::Object(b)));
        // The dead owner.
        assert_eq!(record_owner(&m, 5), Some(RecordOwner::Unresolved));
        // An unreadable record.
        assert_eq!(record_owner(&m, 40), None);
    }

    #[test]
    fn a_lighting_pointer_that_does_not_lead_back_to_its_owner_resolves_to_nothing() {
        let (mut m, a, _) = scene();
        let unresolved = |m: &Mem| record_owner(m, 2) == Some(RecordOwner::Unresolved);
        let set = |m: &mut Mem, l: u32| m.w(RENDER_RECORDS + 0x20 * 2 + RECORD_LIGHTING, l);
        assert_eq!(lighting_owner(&m, lighting(8)), Some(a));
        // No lighting.
        set(&mut m, 0);
        assert!(unresolved(&m));
        // Not at a record's +0x44.
        set(&mut m, lighting(8) + 4);
        assert!(unresolved(&m));
        // Below the array, and past its high-water mark.
        set(&mut m, CACHE_DATA - CACHE_RECORD_SIZE + CACHE_LIGHTING);
        assert!(unresolved(&m));
        set(&mut m, lighting(8));
        m.w(CACHE + 0x38, 8);
        assert!(unresolved(&m));
        m.w(CACHE + 0x38, 64);
        assert!(!unresolved(&m));
        // The owner's cache handle names another record (a stale cache):
        // the record still names its owner for a private record.
        m.w(BODIES + 0x1000 + BODY_RENDER_STATE, 0x4009_0009);
        assert!(unresolved(&m));
        assert_eq!(cache_owner(&m, lighting(8)), Some(a));
        assert_eq!(cache_owner(&m, lighting(8) + 4), None, "not at a record's +0x44");
        m.w(BODIES + 0x1000 + BODY_RENDER_STATE, u32::MAX);
        assert!(unresolved(&m));
        m.w(BODIES + 0x1000 + BODY_RENDER_STATE, 0x4008_0008);
        assert!(!unresolved(&m));
        // A stale owner handle (another salt).
        m.w(CACHE_DATA + CACHE_RECORD_SIZE * 8 + CACHE_OWNER, a ^ 0x0001_0000);
        assert!(unresolved(&m));
        m.w(CACHE_DATA + CACHE_RECORD_SIZE * 8 + CACHE_OWNER, a);
        assert!(!unresolved(&m));
        // No cache.
        m.w(RENDER_STATE_CACHE, 0);
        assert!(unresolved(&m));
    }

    #[test]
    fn an_object_reads_its_nodes_and_sphere() {
        let (m, a, _) = scene();
        let o = read_object(&m, a).unwrap();
        assert_eq!(o.definition, 0xe000_0100);
        assert_eq!(o.nodes.len(), 3);
        assert_eq!(o.nodes[2].position, [2.0, 0.0, 0.0]);
        assert_eq!(o.sphere, ([1.0, 2.0, 3.0], 0.5));
    }

    #[test]
    fn an_object_carries_a_copy_of_its_cache_records_lighting() {
        let (mut m, a, b) = scene();
        // A's cache record is 8 (slot 1 + 7): its lighting at +0x44.
        let at = lighting(8);
        assert_eq!(object_lighting(&m, a, render_state(&m, a).unwrap()), Some(at));
        for i in 0..crate::layout::object_lighting::LIGHTING_BYTES / 4 {
            m.w(at + 4 * i, 0x1000 + i);
        }
        m.w(crate::layout::object_lighting::DEFAULT_VECTOR, 0x0075_0000);
        m.w(crate::layout::object_lighting::DEFAULT_COLOUR, 0x0075_0100);
        for i in 0..3 {
            m.w(0x0075_0004 + 4 * i, 0x2000 + i);
            m.w(0x0075_0100 + 4 * i, 0x3000 + i);
        }
        let o = read_object(&m, a).unwrap();
        let l = o.lighting.expect("A's lighting");
        assert_eq!((l.words[0], l.words[0x1d]), (0x1000, 0x101d));
        let d = o.defaults.expect("the defaults");
        assert_eq!((d.vector, d.colour), ([0x2000, 0x2001, 0x2002], [0x3000, 0x3001, 0x3002]));
        // B's record holds no lighting words here: no copy, still drawn.
        let o = read_object(&m, b).unwrap();
        assert_eq!(o.lighting, None);
        // A record taken by another object: not A's lighting.
        m.w(CACHE_DATA + CACHE_RECORD_SIZE * 8 + CACHE_OWNER, b);
        assert_eq!(object_lighting(&m, a, render_state(&m, a).unwrap()), None);
        m.w(CACHE_DATA + CACHE_RECORD_SIZE * 8 + CACHE_OWNER, a);
        m.w(BODIES + 0x1000 + BODY_RENDER_STATE, u32::MAX);
        assert_eq!(object_lighting(&m, a, render_state(&m, a).unwrap()), None, "no cache record");
    }

    #[test]
    fn a_bad_node_block_reads_as_none() {
        let (mut m, a, _) = scene();
        m.w(BODIES + 0x1000 + 0x114, 0x35 | (0x200 << 16));
        assert_eq!(read_object(&m, a), None, "not a whole node");
        let (mut m, a, _) = scene();
        m.f(BODIES + 0x1000 + 0x200 + 4, f32::NAN);
        assert_eq!(read_object(&m, a), None, "NaN");
    }

    #[test]
    fn an_items_key_is_its_records_section_part_and_implementation() {
        let (mut m, ..) = scene();
        let at = RENDER_RECORDS + RENDER_RECORD_SIZE * 2;
        m.w(at + RECORD_KEY, 0x2000_0000 | 5 << 9 | 3);
        m.w(at + RECORD_IMPLEMENTATION, 2 << 29 | 0x55);
        let k = item_key(&m, ITEMS + ITEM_SIZE).unwrap();
        assert_eq!(k, ItemKey { record: 2, shader: 0x10, section: 5, part: 3, implementation: 2 });
        m.w(at + RECORD_IMPLEMENTATION, 7 << 29);
        assert_eq!(item_key(&m, ITEMS + ITEM_SIZE).unwrap().implementation, 3, "5..7 draw 3");
        assert_eq!(item_key(&m, ITEMS + ITEM_SIZE * 9), None, "no item there");
    }

}

#[cfg(test)]
mod node_row_tests {
    use super::*;
    use crate::testing::Mem;
    use crate::layout::object_nodes::{RECORD_MATRIX, RECORD_NODES};

    const MATRIX: u32 = 0x0068_0000;

    fn record_at(record: u32) -> u32 {
        RENDER_RECORDS + RENDER_RECORD_SIZE * record
    }

    #[test]
    fn a_records_node_rows_are_what_its_draw_uploads() {
        let mut m = Mem::default();
        for i in 0..13 {
            m.f(MATRIX + 4 * i, i as f32);
        }
        m.w(record_at(2) + RECORD_MATRIX, MATRIX);
        m.w(record_at(2) + RECORD_NODES, u32::MAX);
        let rows = vec![[1.0, 4.0, 7.0, 10.0], [2.0, 5.0, 8.0, 11.0], [3.0, 6.0, 9.0, 12.0]];
        assert_eq!(record_rows(&m, 2).unwrap(), rows);
        // Record 3 uploads nothing (no matrix, no node block).
        m.w(record_at(3) + RECORD_NODES, u32::MAX);
        assert!(record_rows(&m, 3).unwrap_err().contains("record 3"));
    }

    /// The sim's views answer as the guest-word reads do, over the same
    /// memory, for everything the extraction reads of an object: the kind,
    /// the definition, the frame (sphere, nodes), the sphere test and the
    /// root value, for live, stale, freed, absent and malformed handles.
    #[cfg(feature = "simulation-readers")]
    mod sim_parity {
        use super::*;
        use crate::layout::object_lighting::root_value;
        use guest_layout::object::header;
        use guest_layout::{Datum, FlatRam, Mem as _, MemMut, Object, ObjectType};
        use sim_objects::synth::Pool;
        use sim_objects::{ObjectTable, PoolMem};

        struct Words<'a>(&'a FlatRam);

        impl GuestRead for Words<'_> {
            fn read_u32(&self, addr: u32) -> Option<u32> {
                let mut b = [0; 4];
                self.0.read_bytes(addr, &mut b).ok()?;
                Some(u32::from_le_bytes(b))
            }
        }

        /// The same memory, with the pool shown through the sim's table.
        struct Sim<'a>(Words<'a>, &'a ObjectTable);

        impl GuestRead for Sim<'_> {
            fn read_u32(&self, addr: u32) -> Option<u32> {
                self.0.read_u32(addr)
            }
            fn with_sim_objects(&self, f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
                f(&PoolMem::new(self.1));
                true
            }
        }

        fn put_nodes(p: &mut Pool, slot: u16, count: u16) {
            let body = p.body(slot);
            body.set(&mut p.ram, Object::NODES_SIZE, 0x34 * count).unwrap();
            body.set(&mut p.ram, Object::NODES_OFFSET, 0x200).unwrap();
            for n in 0..u32::from(count) {
                let m = NodeMatrix { position: [n as f32, 1.0, 2.0], ..NodeMatrix::IDENTITY };
                p.ram.write_bytes(body.addr + 0x200 + 0x34 * n, bytemuck::bytes_of(&m)).unwrap();
            }
        }

        fn body_of(p: &mut Pool, slot: u16, definition: u32, centre: [f32; 3], radius: f32) {
            let body = p.body(slot);
            body.set(&mut p.ram, Object::DEFINITION, Datum(definition)).unwrap();
            body.set(&mut p.ram, Object::BOUND_CENTER, centre).unwrap();
            body.set(&mut p.ram, Object::BOUND_RADIUS, radius).unwrap();
            body.set(&mut p.ram, Object::RENDER_STATE, u32::MAX).unwrap();
        }

        #[test]
        fn the_sim_views_answer_as_the_guest_word_reads_do() {
            let mut p = Pool::new();
            let a = p.add(3, 0x8003, ObjectType::Biped, header::ACTIVE).raw();
            let b = p.add(9, 0x8009, ObjectType::Crate, header::ACTIVE).raw();
            let c = p.add(12, 0x800c, ObjectType::Scenery, header::ACTIVE).raw();
            let gone = p.add(5, 0x8005, ObjectType::Scenery, header::ACTIVE).raw();
            body_of(&mut p, 3, 0xe000_0103, [1.0, 2.0, 3.0], 0.5);
            body_of(&mut p, 9, 0xe000_0109, [-4.0, 0.0, 8.0], 2.0);
            body_of(&mut p, 12, 0xe000_010c, [0.0; 3], 1.0);
            body_of(&mut p, 5, 0xe000_0105, [50.0; 3], 1.0);
            put_nodes(&mut p, 3, 2);
            put_nodes(&mut p, 12, 0);
            // A block whose size is not whole matrices.
            let body = p.body(9);
            body.set(&mut p.ram, Object::NODES_SIZE, 0x35u16).unwrap();
            body.set(&mut p.ram, Object::NODES_OFFSET, 0x200).unwrap();
            // Attached chain: a -> b (root, value 0.5).
            p.body(3).set(&mut p.ram, Object::BODY_KIND, 1u8).unwrap();
            p.body(3).set(&mut p.ram, Object::PARENT, Datum(b)).unwrap();
            p.body(9).set(&mut p.ram, Object::BODY_KIND, 0u8).unwrap();
            p.ram.write_bytes(p.body(9).addr + 0x2b0, &0.5f32.to_bits().to_le_bytes()).unwrap();
            p.free(5);
            for slot in [3, 9, 12] {
                p.header(slot).set(&mut p.ram, guest_layout::ObjectHeader::BODY_SIZE, sim_objects::synth::BODY_SIZE as u16).unwrap();
            }
            p.ram.write_bytes(sim_objects::synth::POOL + 0x40, &0xef67u16.to_le_bytes()).unwrap();
            let table = ObjectTable::import(&p.ram).unwrap().unwrap();
            let words = Words(&p.ram);
            let sim = Sim(Words(&p.ram), &table);
            let handles = [a, b, c, gone, u32::MAX, a ^ 0x0001_0000, 0x8003_0004, 0x8003_0800, 0x8003_0000 | 90];
            for h in handles {
                assert_eq!(kind(&words, h), kind(&sim, h), "kind {h:#x}");
                assert_eq!(definition(&words, h), definition(&sim, h), "definition {h:#x}");
                assert_eq!(read_object(&words, h), read_object(&sim, h), "frame {h:#x}");
                assert_eq!(root_value(&words, h), root_value(&sim, h), "root {h:#x}");
            }
            assert_eq!(kind(&sim, a), Some(ObjectType::Biped as u8));
            assert_eq!(read_object(&sim, a).unwrap().nodes.len(), 2);
            assert!(read_object(&sim, b).is_none(), "misaligned nodes");
            assert_eq!(root_value(&sim, a), Some(0.5f32.to_bits()));
            for (centre, radius) in [([1.0, 2.0, 3.0], 0.1), ([30.0; 3], 1.0), ([-4.0, 0.0, 10.5], 0.4), ([f32::NAN; 3], 1.0)] {
                assert_eq!(object_meets_sphere(&words, centre, radius), object_meets_sphere(&sim, centre, radius), "{centre:?} {radius}");
            }
            assert!(!object_meets_sphere(&sim, [30.0; 3], 1.0), "the freed object's sphere is not there");
            // No pool at all: nothing meets.
            let mut empty = Pool::new();
            empty.ram.write_bytes(sim_objects::synth::POOL + 0x40, &0xef67u16.to_le_bytes()).unwrap();
            let table = ObjectTable::import(&empty.ram).unwrap().unwrap();
            assert!(!object_meets_sphere(&Sim(Words(&empty.ram), &table), [0.0; 3], 1e9));
        }
    }
}
