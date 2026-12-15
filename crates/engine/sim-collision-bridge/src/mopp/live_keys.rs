//! The level shape's key filter pass (`0x001eece0`,
//! `esi` the key array, the shape on the stack, `ret 4`), answered natively
//! while a live hull face is held ([`sim_collision::live_faces`]).
//!
//! Retail runs the filter `0x001ef3e0` on every key and shifts the rejected
//! ones out (`0x001eecf5..0x001eed2b`). This keeps the keys
//! [`crate::mopp::ray::callbacks::level_key`] keeps, in order, and, when the call comes from the level's
//! box query (return address [`BOX_QUERY_RETURN`]), appends the type 6 keys
//! of the faces the query box meets. The filter itself never sees a type 6
//! key: its jump table covers types 1 to 5.
//!
//! The oriented query `0x001ee820` (return address `0x001ee852`) gets the
//! filtering and no keys: its volume is a transform and half extents in the
//! caller's frame (`[ebp+8]`, `[ebp+0xc]`, `[ebp+0x10]`), not a box.
//!
//! With no face held the answer is `Ok(None)` before any read and the lifted
//! pass runs. A key the filter port does not answer (type 0, 6 or 7, an
//! unreadable word), an array that cannot be written, or a grow off the
//! allocator model hands the whole pass back to the guest, writing nothing,
//! and counts in [`sim_collision::live_faces::Stats::declined`].
//!
//! On a wide map (a level installed with its collidables,
//! [`wide_keys::active`]) the pass is answered whatever is held
//! ([`filter_wide`]): the keys [`wide_keys::keeps`] keeps (type 7 keys that
//! name a collidable and no broken pane, live faces), then the live faces under the box. It
//! never hands back: retail's filter would read a type 7 key through its
//! jump table, and a retail key names guest geometry a wide map lacks.
//!
//! Registers, from `pop edi; ret 4`: ESP past the return address and one
//! argument; EBX, EBP, ESI, EDI as they entered; EAX the kept key count; ECX,
//! EDX scratch (left as they were); the flags as the loop leaves them.
//! Not retail: the appended keys.

use crate::glue::{Memory, logic_flags, sub_flags};
use crate::mopp::boxq::grow;
use crate::mopp::ray::callbacks::level_key_in;
use crate::mopp::wide_keys;
use crate::preflight::CollisionMemory;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_collision::layout::mopp_box as l;
use sim_collision::live_faces;
use sim_collision::wide_level::StructureGeo;

/// Where `0x001eea50`, the level's box query, resumes after the pass.
pub const BOX_QUERY_RETURN: u32 = 0x001e_ea78;
/// Where `0x001ee820`, the oriented query, resumes after the pass.
pub const ORIENTED_QUERY_RETURN: u32 = 0x001e_e852;
/// The box's minimum corner; the maximum is at [`l::AABB_MAX`].
const AABB_MIN: u32 = 0;
/// More keys than any query returns; a larger size is not an array.
const MAX_KEYS: u32 = 1 << 20;

/// What a pass decided, before anything is written.
struct Plan {
    array: u32,
    data: u32,
    /// Every key the array held, in order.
    original: Vec<u32>,
    kept: Vec<u32>,
    live: Vec<u32>,
}

fn plan(c: &CpuAbi, g: &impl Memory, mut keep: impl FnMut(u32) -> Option<bool>) -> Option<Plan> {
    let array = c.esi;
    let ret = g.u32(c.esp).ok()?;
    let data = g.u32(array.wrapping_add(l::DATA)).ok()?;
    let size = g.u32(array.wrapping_add(l::SIZE)).ok()?;
    let capacity = g.u32(array.wrapping_add(l::CAPACITY)).ok()? & l::CAPACITY_MASK;
    if size > capacity || size > MAX_KEYS {
        return None;
    }
    let mut original = Vec::with_capacity(size as usize);
    let mut kept = Vec::with_capacity(size as usize);
    for i in 0..size {
        let key = g.u32(data.wrapping_add(i.wrapping_mul(4))).ok()?;
        original.push(key);
        if keep(key)? {
            kept.push(key);
        }
    }
    let mut live = Vec::new();
    if ret == BOX_QUERY_RETURN {
        let at = |base: u32| -> Option<[f32; 3]> {
            let mut v = [0.0; 3];
            for (k, x) in v.iter_mut().enumerate() {
                *x = f32::from_bits(g.u32(base.wrapping_add(4 * k as u32)).ok()?);
            }
            Some(v)
        };
        let min = at(c.ebx.wrapping_add(AABB_MIN))?;
        let max = at(c.ebx.wrapping_add(l::AABB_MAX))?;
        live_faces::overlapping(min, max, &mut live);
    }
    Some(Plan {
        array,
        data,
        original,
        kept,
        live,
    })
}

fn put(g: &mut impl CollisionMemory, at: u32, words: &[u32]) -> Result<(), GuestFault> {
    for (i, w) in words.iter().enumerate() {
        g.write_bytes(at.wrapping_add(4 * i as u32), &w.to_le_bytes(), 1)?;
    }
    Ok(())
}

/// The flags the loop's last compare leaves: the index met the size (an
/// empty array's `test eax, eax`); then EAX the kept count and `ret 4`.
fn finish(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    original: usize,
    kept: u32,
) -> Result<TransferAbi, GuestFault> {
    if original == 0 {
        logic_flags(c, 0);
    } else {
        sub_flags(c, kept, kept, 32);
    }
    c.eax = kept;
    g.ret(c, 4)
}

/// Writes a planned pass. On a retail map (`wide` false) an array that
/// cannot be written, or a grow off the allocator model, hands the pass
/// back (`Ok(None)`) with the array as the guest left it. On a wide map
/// the pass is always answered: an array that cannot be written is
/// answered empty where its size can be, and a grow that fails leaves the
/// kept keys without the live ones, each a gap logged once.
fn commit(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    p: Plan,
    wide: bool,
) -> Result<Option<TransferAbi>, GuestFault> {
    let kept = p.kept.len() as u32;
    let size_at = p.array.wrapping_add(l::SIZE);
    let removed = p.kept.len() != p.original.len();
    if (removed || !p.live.is_empty())
        && !(g.writable(p.data, 4 * kept.max(1)) && g.writable(size_at, 4))
    {
        if !wide {
            return Ok(None);
        }
        logging::gap!(
            (),
            "physics: the level key pass cannot write its array {:#010x} on a wide map; answered empty",
            p.array
        );
        return empty(c, g, p.array, p.original.len()).map(Some);
    }
    // Retail's shift, then its size: written first so the grow below sees
    // the filtered array, as retail's append does.
    if removed || !p.live.is_empty() {
        put(g, p.data, &p.kept)?;
        put(g, size_at, &[kept])?;
    }
    if !p.live.is_empty() {
        match grow(&*g, p.array, p.data, kept, &p.live) {
            Ok(growth) => {
                for (at, word) in growth.stores {
                    g.write_bytes(at, &word.to_le_bytes(), 1)?;
                }
            }
            Err(_) if wide => logging::gap!(
                (),
                "physics: the level key array {:#010x} cannot grow by {} live keys on a wide map; they are left out",
                p.array,
                p.live.len()
            ),
            Err(_) => {
                put(g, p.data, &p.original)?;
                put(g, size_at, &[p.original.len() as u32])?;
                return Ok(None);
            }
        }
    }
    finish(c, g, p.original.len(), kept).map(Some)
}

/// A wide map's pass answered with no keys: the size 0 where it can be
/// written, EAX 0.
fn empty(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    array: u32,
    original: usize,
) -> Result<TransferAbi, GuestFault> {
    let size_at = array.wrapping_add(l::SIZE);
    if g.writable(size_at, 4) {
        put(g, size_at, &[0])?;
    }
    finish(c, g, original, 0)
}

fn filter(c: &mut CpuAbi, g: &mut impl CollisionMemory) -> Result<Option<TransferAbi>, GuestFault> {
    let planned = {
        let mem = &*g;
        plan(c, mem, |key| level_key_in(mem, None, key).ok())
    };
    match planned {
        Some(p) => commit(c, g, p, false),
        None => Ok(None),
    }
}

/// The pass on a wide map whose collidables are `geo`: the keys
/// [`wide_keys::keeps`] keeps, in order, then from the box query the live
/// faces under its box. Always answered: the lifted pass, whose filter
/// would read a type 7 key through retail's jump table, never runs. An
/// array that cannot be read is answered empty, a gap logged once.
pub fn filter_wide(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    geo: &StructureGeo,
) -> Result<TransferAbi, GuestFault> {
    let Some(p) = plan(c, &*g, |key| Some(wide_keys::keeps(&*g, geo, key))) else {
        logging::gap!(
            (),
            "physics: the level key pass cannot read its array {:#010x} on a wide map; answered empty",
            c.esi
        );
        return empty(c, g, c.esi, 0);
    };
    match commit(c, g, p, true)? {
        Some(t) => Ok(t),
        // `commit` answers every wide pass.
        None => empty(c, g, c.esi, 0),
    }
}

/// `0x001eece0` at its entry. On a wide map the pass is always answered
/// ([`filter_wide`]). On a retail map `Ok(None)` when no face is held,
/// before any read; otherwise the pass is answered, or handed back
/// (counted) with nothing written.
pub fn level_keys(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
) -> Result<Option<TransferAbi>, GuestFault> {
    if let Some(geo) = wide_keys::active() {
        return filter_wide(c, g, &geo).map(Some);
    }
    if !live_faces::any() {
        return Ok(None);
    }
    let answer = filter(c, g)?;
    if answer.is_none() {
        live_faces::note_declined();
    }
    Ok(answer)
}

/// [`level_keys`] on a retail map without the held-face gate: the
/// filtering and, from the box query, whatever faces are held. The
/// differential compares this with the lifted pass.
pub fn filter_only(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
) -> Result<Option<TransferAbi>, GuestFault> {
    filter(c, g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mopp::live_child::tests::FACES;
    use crate::mopp::ray::callbacks::data;
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_collision::hulls::{self, Hull};
    use sim_havok::layout as h;

    const BASE: u32 = 0x30000;
    const SP: u32 = BASE + 0x800;
    const AABB: u32 = BASE + 0x900;
    const ARRAY: u32 = BASE + 0xa00;
    const DATA: u32 = BASE + 0xb00;
    const BSP_HEADER: u32 = BASE + 0xc00;
    const SURFACES: u32 = BASE + 0xd00;
    const BITS: u32 = BASE + 0xe00;
    const STRUCTURE: u32 = BASE + 0xf00;
    const INSTANCES: u32 = BASE + 0x1000;
    const DEFINITIONS: u32 = BASE + 0x1100;
    const SURFACES_5: u32 = BASE + 0x1200;
    const HEAP: u32 = BASE + 0x1c00;
    const SHAPE: u32 = 0x7777_0000;

    const ALLOCATE_SLOT: u32 = 0x10;
    const ALLOCATE: u32 = 0x0014_72c0;
    const FREE_SLOT: u32 = 0x14;
    const FREE: u32 = 0x0014_7320;

    /// Type 1 surfaces: 0 plain, 1 breakable and broken, 2 breakable and
    /// intact.
    const PLAIN: u32 = 1 << 29;
    const BROKEN: u32 = 1 << 29 | 1;
    const INTACT: u32 = 1 << 29 | 2;
    const TYPE_2: u32 = 2 << 29 | 7;
    const TYPE_5: u32 = 5 << 29;

    /// The box `0..2` on every axis, invented.
    fn cube() -> Hull {
        Hull {
            planes: vec![
                [1.0, 0.0, 0.0, 2.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 2.0],
                [0.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 2.0],
                [0.0, 0.0, -1.0, 0.0],
            ],
        }
    }

    fn put_box(g: &mut Guest, min: [f32; 3], max: [f32; 3]) {
        for a in 0..3 {
            g.set_u32(AABB + 4 * a, min[a as usize].to_bits()).unwrap();
            g.set_u32(AABB + l::AABB_MAX + 4 * a, max[a as usize].to_bits())
                .unwrap();
        }
    }

    /// An invented level: the structure BSP's surfaces, the breakable bits
    /// (surface 2's bit set, surface 1's clear), one instance of one
    /// definition with a plain surface, and the allocator the grow uses.
    fn level() -> Guest {
        let mut g = Guest::new();
        g.map(BASE, 0x2000, 0, Permissions::RW).unwrap();
        g.map(0x004e_0000, 0xe000, 0x8_0000, Permissions::RW)
            .unwrap();
        g.map(0x0045_7000, 0x2a000, 0x2000, Permissions::RW)
            .unwrap();
        let (system, table, pool) = (BASE + 0x1800, BASE + 0x1840, BASE + 0x1900);
        for (at, value) in [
            (data::STRUCTURE_BSP, BSP_HEADER),
            (BSP_HEADER + 0x2c, SURFACES),
            (SURFACES + 8 + 4, 8 | 3 << 8),
            (SURFACES + 16 + 4, 8 | 4 << 8),
            (data::BREAKABLE_BITS, BITS),
            (BITS + 1, 1 << 4),
            (data::STRUCTURE, STRUCTURE),
            (STRUCTURE + 0x144, INSTANCES),
            (STRUCTURE + 0x13c, DEFINITIONS),
            (DEFINITIONS + 0x9c, SURFACES_5),
            (h::MEMORY_SYSTEM, system),
            (system, table),
            (table + ALLOCATE_SLOT, ALLOCATE),
            (table + FREE_SLOT, FREE),
            (h::POOL_MODE, 1),
            (h::DIRECTORY_POOL, pool),
            (pool, h::DIRECTORY_VTABLE),
            (h::DIRECTORY_VTABLE + 8, 0x0022_c0d0),
            (h::DIRECTORY_VTABLE + 0xc, 0x0022_c280),
            (h::DIRECTORY_VTABLE + 0x10, 0x0022_c300),
            (h::DIRECTORY_VTABLE + 0x14, 0x0022_c320),
            (pool + h::DIR_BASE, HEAP),
            (pool + h::DIR_BYTES, 0x200),
            (pool + h::DIR_COUNT, 0),
        ] {
            g.set_u32(at, value).unwrap();
        }
        g
    }

    /// The array `keys` with `capacity`, the stack `[ret, shape]`, and the
    /// registers a caller leaves.
    fn enter(g: &mut Guest, ret: u32, keys: &[u32], capacity: u32) -> CpuAbi {
        for (i, k) in keys.iter().enumerate() {
            g.set_u32(DATA + 4 * i as u32, *k).unwrap();
        }
        for (at, v) in [
            (ARRAY + l::DATA, DATA),
            (ARRAY + l::SIZE, keys.len() as u32),
            (ARRAY + l::CAPACITY, capacity),
            (SP, ret),
            (SP + 4, SHAPE),
        ] {
            g.set_u32(at, v).unwrap();
        }
        CpuAbi {
            esp: SP,
            esi: ARRAY,
            ebx: AABB,
            edi: 0xd1d1,
            ebp: 0xb2b2,
            ecx: 0xc3c3,
            edx: 0xd4d4,
            ..CpuAbi::default()
        }
    }

    fn call(g: &mut Guest, ret: u32, keys: &[u32], capacity: u32) -> (CpuAbi, Option<TransferAbi>) {
        let mut c = enter(g, ret, keys, capacity);
        let t = level_keys(&mut c, g).unwrap();
        (c, t)
    }

    fn keys_of(g: &Guest) -> Vec<u32> {
        let size = g.u32(ARRAY + l::SIZE).unwrap();
        let data = g.u32(ARRAY + l::DATA).unwrap();
        (0..size).map(|i| g.u32(data + 4 * i).unwrap()).collect()
    }

    fn faces(min: [f32; 3], max: [f32; 3]) -> Vec<u32> {
        let mut out = Vec::new();
        live_faces::overlapping(min, max, &mut out);
        out
    }

    #[test]
    fn with_nothing_published_it_declines_before_any_read() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(Vec::new());
        assert!(!live_faces::any());
        // No memory is mapped, and ESP is garbage: any read would fault.
        let mut g = Guest::new();
        let mut c = CpuAbi {
            esp: 0x1234,
            esi: 0x5678,
            ..CpuAbi::default()
        };
        let before = live_faces::stats();
        assert!(level_keys(&mut c, &mut g).unwrap().is_none());
        assert_eq!(live_faces::stats(), before, "not even counted");
        assert_eq!((c.esp, c.eax), (0x1234, 0));
    }

    #[test]
    fn the_filter_keeps_what_retail_keeps_in_order() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(Vec::new());
        let mut g = level();
        let mut c = enter(
            &mut g,
            0x1234_5678,
            &[PLAIN, BROKEN, TYPE_2, INTACT, TYPE_5],
            8,
        );
        let t = filter_only(&mut c, &mut g).unwrap().unwrap();
        assert_eq!(t.target_pc, 0x1234_5678);
        assert_eq!(keys_of(&g), [PLAIN, TYPE_2, INTACT, TYPE_5]);
        assert_eq!(g.u32(ARRAY + l::SIZE).unwrap(), 4);
        assert_eq!(
            (c.esp, c.esi, c.ebx, c.edi, c.ebp),
            (SP + 8, ARRAY, AABB, 0xd1d1, 0xb2b2)
        );
        assert_eq!(c.eax, 4);
    }

    #[test]
    fn the_box_query_gets_the_kept_keys_then_the_faces_its_box_meets() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        assert!(live_faces::any());
        let mut g = level();
        let (min, max) = ([-1.0; 3], [3.0; 3]);
        put_box(&mut g, min, max);
        let live = faces(min, max);
        assert_eq!(live.len(), 6);
        let (c, t) = call(&mut g, BOX_QUERY_RETURN, &[PLAIN, BROKEN, TYPE_2], 8);
        assert_eq!(t.unwrap().target_pc, BOX_QUERY_RETURN);
        let mut want = vec![PLAIN, TYPE_2];
        want.extend(&live);
        assert_eq!(keys_of(&g), want);
        assert!(live.windows(2).all(|w| w[0] < w[1]), "ascending");
        assert!(live.iter().all(|&k| k >> 29 == 6));
        assert_eq!(g.u32(ARRAY + l::SIZE).unwrap(), 8);
        assert_eq!(
            (c.esp, c.edi, c.ebp, c.esi, c.ebx),
            (SP + 8, 0xd1d1, 0xb2b2, ARRAY, AABB)
        );
        assert_eq!((c.ecx, c.edx), (0xc3c3, 0xd4d4));
        hulls::publish(Vec::new());
    }

    #[test]
    fn a_box_that_misses_the_cube_appends_none() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let mut g = level();
        put_box(&mut g, [10.0; 3], [12.0; 3]);
        let (_, t) = call(&mut g, BOX_QUERY_RETURN, &[PLAIN, BROKEN, TYPE_2], 8);
        assert!(t.is_some());
        assert_eq!(keys_of(&g), [PLAIN, TYPE_2]);
        hulls::publish(Vec::new());
    }

    #[test]
    fn the_oriented_query_is_filtered_and_gets_no_keys() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let mut g = level();
        put_box(&mut g, [-1.0; 3], [3.0; 3]);
        let (_, t) = call(&mut g, ORIENTED_QUERY_RETURN, &[PLAIN, BROKEN, TYPE_2], 8);
        assert_eq!(t.unwrap().target_pc, ORIENTED_QUERY_RETURN);
        assert_eq!(keys_of(&g), [PLAIN, TYPE_2]);
        hulls::publish(Vec::new());
    }

    #[test]
    fn a_full_array_grows_through_the_memory_system() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let mut g = level();
        // Meets the x = 0 and y = 0 faces: two kept keys and two live ones
        // in an array of room three.
        let (min, max) = ([-1.0, -1.0, 0.5], [0.5, 0.5, 1.5]);
        put_box(&mut g, min, max);
        let live = faces(min, max);
        assert_eq!(live.len(), 2);
        let (_, t) = call(
            &mut g,
            BOX_QUERY_RETURN,
            &[PLAIN, BROKEN, TYPE_2],
            3 | h::ARRAY_NOT_OWNED,
        );
        assert!(t.is_some());
        let mut want = vec![PLAIN, TYPE_2];
        want.extend(&live);
        assert_eq!(keys_of(&g), want);
        assert_eq!(g.u32(ARRAY + l::DATA).unwrap(), HEAP, "the new block");
        assert!(g.u32(ARRAY + l::CAPACITY).unwrap() & l::CAPACITY_MASK >= 4);
        hulls::publish(Vec::new());
    }

    #[test]
    fn a_type_7_key_hands_the_pass_back_and_writes_nothing() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let mut g = level();
        put_box(&mut g, [-1.0; 3], [3.0; 3]);
        let before = live_faces::stats().declined;
        let (c, t) = call(
            &mut g,
            BOX_QUERY_RETURN,
            &[PLAIN, BROKEN, 7 << 29, TYPE_2],
            8,
        );
        assert!(t.is_none());
        assert_eq!(keys_of(&g), [PLAIN, BROKEN, 7 << 29, TYPE_2]);
        assert_eq!((c.esp, c.eax), (SP, 0));
        assert_eq!(live_faces::stats().declined, before + 1);
        hulls::publish(Vec::new());
    }

    #[test]
    fn on_a_wide_map_the_pass_keeps_the_wide_keys_then_the_faces_its_box_meets() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let geo = crate::mopp::wide_keys::tests::level();
        let mut g = level();
        let (min, max) = ([-1.0; 3], [3.0; 3]);
        put_box(&mut g, min, max);
        let live = faces(min, max);
        let (a, b) = (0xe000_0000, sim_collision::wide_level::physics::pack(0x1_0002).unwrap());
        let mut c = enter(&mut g, BOX_QUERY_RETURN, &[a, b], 8);
        let t = filter_wide(&mut c, &mut g, &geo).unwrap();
        assert_eq!(t.target_pc, BOX_QUERY_RETURN);
        let mut want = vec![a, b];
        want.extend(&live);
        assert_eq!(keys_of(&g), want);
        assert_eq!((c.eax, c.esp, c.esi, c.ebx), (2, SP + 8, ARRAY, AABB));
        hulls::publish(Vec::new());
    }

    #[test]
    fn on_a_wide_map_a_stale_live_key_goes_and_the_order_stays() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(Vec::new());
        let geo = crate::mopp::wide_keys::tests::level();
        let mut g = level();
        let stale = live_faces::key(0xfff0, 3);
        let mut c = enter(&mut g, ORIENTED_QUERY_RETURN, &[0xe000_0002, stale, 0xe000_0000], 8);
        let t = filter_wide(&mut c, &mut g, &geo).unwrap();
        assert_eq!(t.target_pc, ORIENTED_QUERY_RETURN);
        assert_eq!(keys_of(&g), [0xe000_0002, 0xe000_0000]);
        assert_eq!(c.eax, 2);
    }

    #[test]
    #[should_panic(expected = "of type 1 on a wide map")]
    fn on_a_wide_map_a_retail_key_in_the_pass_is_a_gap() {
        let geo = crate::mopp::wide_keys::tests::level();
        let mut g = level();
        let mut c = enter(&mut g, ORIENTED_QUERY_RETURN, &[PLAIN, 0xe000_0000], 8);
        let _ = filter_wide(&mut c, &mut g, &geo);
    }

    #[test]
    fn an_unwritable_grow_restores_the_array() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(vec![cube()]);
        let mut g = level();
        // The allocator's vtable slot names a body the model does not cover.
        g.set_u32(BASE + 0x1840 + ALLOCATE_SLOT, 0x1111_1111)
            .unwrap();
        let (min, max) = ([-1.0, -1.0, 0.5], [0.5, 0.5, 1.5]);
        put_box(&mut g, min, max);
        let (_, t) = call(
            &mut g,
            BOX_QUERY_RETURN,
            &[PLAIN, BROKEN, TYPE_2],
            3 | h::ARRAY_NOT_OWNED,
        );
        assert!(t.is_none());
        assert_eq!(
            keys_of(&g),
            [PLAIN, BROKEN, TYPE_2],
            "the array is as the guest left it"
        );
        hulls::publish(Vec::new());
    }

    /// A patch at lattice cell `[0, 0]`, flat at 1 wu.
    fn flat_patch() -> std::sync::Arc<sim_collision::patches::Grid> {
        let heights = vec![512u16; 65 * 65];
        std::sync::Arc::new(sim_collision::patches::Grid::new([0, 0], 0, heights, [0; 64]).unwrap())
    }

    #[test]
    fn the_box_query_appends_the_patch_keys_under_its_box_and_the_oriented_query_none() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        hulls::publish(Vec::new());
        sim_collision::patches::publish(vec![flat_patch()]);
        assert!(live_faces::any(), "a patch alone is a live face");
        let mut g = level();
        // Cells 1 and 2 along each axis: four planar cells, a key each.
        let (min, max) = ([0.75, 0.75, 0.0], [1.2, 1.2, 2.0]);
        put_box(&mut g, min, max);
        let live = faces(min, max);
        assert_eq!(live.len(), 4);
        assert!(live.iter().all(|k| k & live_faces::PATCH_BIT != 0));
        let (_, t) = call(
            &mut g,
            BOX_QUERY_RETURN,
            &[PLAIN, BROKEN, TYPE_2],
            3 | h::ARRAY_NOT_OWNED,
        );
        assert!(t.is_some());
        let mut want = vec![PLAIN, TYPE_2];
        want.extend(&live);
        assert_eq!(keys_of(&g), want);

        let mut g = level();
        put_box(&mut g, min, max);
        let (_, t) = call(&mut g, ORIENTED_QUERY_RETURN, &[PLAIN, BROKEN, TYPE_2], 8);
        assert!(t.is_some());
        assert_eq!(keys_of(&g), [PLAIN, TYPE_2]);
        sim_collision::patches::publish(Vec::new());
        assert!(!live_faces::any());
    }
}
