//! The level collection's child for a live face key (`0x001ef950`, the
//! level's `vt[+0x34]`, thiscall, key and buffer on the stack, `ret 8`).
//!
//! A key of type 6 (`key >> 29`, [`sim_collision::live_faces::KEY_TYPE`])
//! names a face of a live hull. A live one is written as the polygon
//! `0x001edd00` writes for a level surface ([`sim_havok::structure::build_live`],
//! flag 1, owner -1), with a valid structure material row ([`material_row`]); a stale one
//! as the empty shape [`super::ray::callbacks::level_child`] gives a rejected
//! key. On a retail map any other key is declined, and the lifted
//! `0x001ef950` runs; on a wide map every key is answered
//! ([`super::wide_keys`]) and the lifted getter never runs.
//!
//! The polygon has no tail (`+0x08`, [`sim_havok::structure::LIVE_TAIL`]),
//! where retail's has the key. Halo's cast collector `0x001822f0` (a
//! vehicle's wheels) decodes a nonzero tail as a structure surface (type 1)
//! or an instanced geometry's surface (any other type) and fetches that
//! surface's plane; a live key names neither. With no tail it takes the
//! contact's normal and the material of `+0x18` (`0x001ee410`), reading
//! nothing else. The surface flags (`+0x1a`) are 0, which keeps the two
//! readers of a contact's key and surface word away: `0x001da550` (bit
//! `0x08`) and `0x001d87b0` (bit `0x20`).
//!
//! Registers, from the getter's exits (`pop edi; pop esi; pop ecx; ret 8`):
//! ECX, ESI, EDI and EBX come back as they entered, EBP is untouched, EAX is
//! the buffer, and EDX and the flags are scratch (left as they were).
//!
//! Not retail: the level never has a type 6 key (its filter `0x001ef3e0`
//! has entries for types 1 to 5 only; [`super::live_keys`] appends them
//! after filtering to box queries, and the ray collector feeds them to
//! [`super::ray::callbacks::level_key`] and `level_child`, which write the
//! same polygon through [`write_face`]). See `docs/engine/sim-havok/havok-structure.md`,
//! "Live hull faces".

use crate::glue::Memory;
use crate::preflight::CollisionMemory;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_collision::layout;
use sim_collision::live_faces::{self, KEY_TYPE};
use sim_havok::mem::{Journal, Words};
use sim_collision::wide_level::StructureGeo;
use sim_havok::structure::build_live;

use super::ray::callbacks::empty_shape;
use super::wide_keys;

/// The word `hulls_hit` takes a live hull's material from: a half-word. Its
/// value is the global material id [`material_row`] prefers.
const DEFAULT_MATERIAL: u32 = 0x0047_d8e0;

/// The row of the active structure's material table a live face names at
/// `+0x18`: `0x1ee410` (owner -1) takes it as a signed row, unchecked, and
/// `0x182b90` reads the friction pair from a null row when the row's id is
/// `0xffff`, negative or not below the global count. The first row with a
/// valid id, or the first with the [`DEFAULT_MATERIAL`] id if there is one.
/// `None` for no table, no valid row or an unreadable table.
///
/// Each live child asks, and the scan reads every row of a table that is tag
/// data, fixed while the map is loaded: the answer is kept against the words
/// that locate the table ([`MaterialKey`]), and the row it named is read
/// again to check it still holds the id it was chosen for.
fn material_row(g: &impl CollisionMemory) -> Option<u16> {
    let structure = g.u32(layout::ACTIVE_STRUCTURE).ok()?;
    let count = g.u32(structure.wrapping_add(layout::STRUCTURE_MATERIAL_COUNT)).ok()? as i32;
    let table = g.u32(structure.wrapping_add(layout::STRUCTURE_MATERIALS)).ok()?;
    let scenario = g.u32(layout::SCENARIO).ok()?;
    let globals = g.u32(scenario.wrapping_add(layout::GLOBAL_MATERIAL_COUNT)).ok()? as i32;
    let preferred = g.u16(DEFAULT_MATERIAL).ok()? as i16;
    let key = MaterialKey { structure, count, table, globals, preferred };
    let row_id = |row: u16| {
        g.u16(table.wrapping_add(u32::from(row) * layout::STRUCTURE_MATERIAL_ROW + layout::STRUCTURE_MATERIAL_ID))
            .ok()
    };
    if let Some((held, answer)) = MATERIAL_ROW.get()
        && held == key
        && answer.is_none_or(|(row, id)| row_id(row) == Some(id))
    {
        return answer.map(|(row, _)| row);
    }
    let answer = material_row_scan(g, key);
    let answer = match answer {
        Some(row) => Some((row, row_id(row)?)),
        None => None,
    };
    MATERIAL_ROW.set(Some((key, answer)));
    answer.map(|(row, _)| row)
}

/// The words [`material_row`]'s answer depends on, besides the table's rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct MaterialKey {
    structure: u32,
    count: i32,
    table: u32,
    globals: i32,
    preferred: i16,
}

thread_local! {
    /// The last [`material_row`] answer: its key, and the row with the id it held.
    static MATERIAL_ROW: std::cell::Cell<Option<(MaterialKey, Option<(u16, u16)>)>> = const { std::cell::Cell::new(None) };
    /// The face [`write_face`] builds into, kept between calls.
    static FACE: std::cell::RefCell<live_faces::Face> = const {
        std::cell::RefCell::new(live_faces::Face::empty())
    };
}

/// Forgets the kept [`material_row`] answer (the tests' tables change under it).
#[cfg(test)]
pub(crate) fn forget_material_row() {
    MATERIAL_ROW.set(None);
}

/// [`material_row`]'s scan of the table, uncached.
fn material_row_scan(g: &impl CollisionMemory, key: MaterialKey) -> Option<u16> {
    let MaterialKey { count, table, globals, preferred, .. } = key;
    let mut first = None;
    // The polygon's row is an `i16`: at most 0x8000 rows.
    for row in 0..count.clamp(0, 0x8000) {
        let at = table
            .wrapping_add(row as u32 * layout::STRUCTURE_MATERIAL_ROW + layout::STRUCTURE_MATERIAL_ID);
        let id = g.u16(at).ok()? as i16;
        if id < 0 || i32::from(id) >= globals {
            continue;
        }
        if id == preferred {
            return Some(row as u16);
        }
        first.get_or_insert(row as u16);
    }
    first
}

struct View<'a, M>(&'a M);

impl<M: Memory> Words for View<'_, M> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The shape `0x001ef950` gives a type 6 `key` in `buffer` (not null): a
/// live face's polygon with a valid material row, or the empty shape for a
/// stale key or a table with no valid row (counted as declined). `false`
/// when nothing could be written (an unwritable buffer, a ring the builder
/// refuses). Shared by the guest getter above and the Rust level child
/// ([`super::ray::callbacks::level_child`]).
pub(crate) fn write_face(
    g: &mut impl CollisionMemory,
    key: u32,
    buffer: u32,
) -> Result<bool, GuestFault> {
    // The face is built into the thread's buffer, not a new ring a call.
    FACE.with_borrow_mut(|face| write_face_in(g, key, buffer, face))
}

fn write_face_in(
    g: &mut impl CollisionMemory,
    key: u32,
    buffer: u32,
    face: &mut live_faces::Face,
) -> Result<bool, GuestFault> {
    if !live_faces::face_into(key, face) {
        return Ok(empty_shape(g, buffer).is_ok());
    }
    let Some(material) = material_row(&*g) else {
        live_faces::note_declined();
        return Ok(empty_shape(g, buffer).is_ok());
    };
    let writes = {
        let view = View(&*g);
        let mut j = Journal::new(&view);
        if build_live(&mut j, buffer, key, &face.ring, material).is_err() {
            return Ok(false);
        }
        j.finish()
    };
    if writes.keys().any(|&at| !g.writable(at, 4)) {
        return Ok(false);
    }
    for (at, v) in writes {
        g.write_bytes(at, &v.to_le_bytes(), 1)?;
    }
    Ok(true)
}

/// `0x001ef950` at its entry. On a retail map, `Ok(None)` for a key that
/// is not type 6, or one this cannot write (an unwritable buffer, a ring
/// the builder refuses): the guest runs and answers as it does. On a wide
/// map every key is answered ([`wide_keys::write_child`]) and the lifted
/// getter never runs. Otherwise the shape is written, EAX is the buffer
/// (0 for a null buffer, which gets nothing), and the call returns,
/// popping its two stack words. Only EAX and ESP change.
pub fn level_child_live(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
) -> Result<Option<TransferAbi>, GuestFault> {
    level_child_on(c, g, wide_keys::active().as_deref())
}

/// [`level_child_live`] on the map whose collidables are `wide` (none on a
/// retail map).
pub fn level_child_on(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    wide: Option<&StructureGeo>,
) -> Result<Option<TransferAbi>, GuestFault> {
    let key = g.u32(c.esp.wrapping_add(4))?;
    if let Some(geo) = wide {
        let buffer = g.u32(c.esp.wrapping_add(8))?;
        if buffer != 0 {
            wide_keys::write_child(g, geo, key, buffer)?;
        }
        c.eax = buffer;
        return Ok(Some(g.ret(c, 8)?));
    }
    if key >> 29 != KEY_TYPE {
        return Ok(None);
    }
    let buffer = g.u32(c.esp.wrapping_add(8))?;
    if buffer != 0 && !write_face(g, key, buffer)? {
        return Ok(None);
    }
    c.eax = buffer;
    Ok(Some(g.ret(c, 8)?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sim_collision::live_faces::Lookup;
    use crate::mopp::ray::callbacks::data;
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_collision::hulls::Hull;
    use sim_havok::structure::{self, Args, FEATURE_BITS, POLYGON_RADIUS, POLYGON_VTABLE};
    use std::sync::Mutex;

    /// The faces are one process-wide set; these tests publish to it.
    pub(crate) static FACES: Mutex<()> = Mutex::new(());

    const ARENA: u32 = 0x0001_0000;
    const GLOBALS: u32 = 0x0040_0000;
    const BSP: u32 = ARENA + 0x100;
    const SURFACES: u32 = ARENA + 0x200;
    const EDGES: u32 = ARENA + 0x300;
    const VERTICES: u32 = ARENA + 0x400;
    const SHAPE: u32 = ARENA + 0x1000;
    const OTHER: u32 = ARENA + 0x2000;
    const SP: u32 = ARENA + 0xf000;
    const RETURN: u32 = 0xabcd_ef00;
    const SENTINEL: u32 = 0x5a5a_5a5a;
    const RADIUS: u32 = 0x3c23_d70a;
    const DEFAULT: u16 = 0xffff;
    const STRUCTURE: u32 = ARENA + 0x3000;
    const TABLE: u32 = ARENA + 0x3100;
    const SCENARIO_AT: u32 = ARENA + 0x3400;
    const GLOBALS_COUNT: u32 = 100;

    fn guest() -> Guest {
        let mut g = Guest::new();
        g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
        g.map(GLOBALS, 0x12_0000, 0x1_0000, Permissions::RW)
            .unwrap();
        g.set_u32(POLYGON_RADIUS, RADIUS).unwrap();
        g.set_u16(DEFAULT_MATERIAL, DEFAULT).unwrap();
        material_table(&mut g, &[7]);
        for at in (0..0x80).step_by(4) {
            g.set_u32(SHAPE + at, SENTINEL).unwrap();
        }
        g
    }

    /// Invented: the structure at `STRUCTURE`, its table at `TABLE` with one
    /// row per id, and a global table of `GLOBALS_COUNT` materials.
    fn material_table(g: &mut Guest, ids: &[u16]) {
        // The tests rewrite one table in place, which a map never does.
        forget_material_row();
        g.set_u32(layout::ACTIVE_STRUCTURE, STRUCTURE).unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_MATERIAL_COUNT, ids.len() as u32)
            .unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_MATERIALS, TABLE).unwrap();
        g.set_u32(layout::SCENARIO, SCENARIO_AT).unwrap();
        g.set_u32(SCENARIO_AT + layout::GLOBAL_MATERIAL_COUNT, GLOBALS_COUNT)
            .unwrap();
        for (i, id) in ids.iter().enumerate() {
            let at = TABLE + i as u32 * layout::STRUCTURE_MATERIAL_ROW + layout::STRUCTURE_MATERIAL_ID;
            g.set_u16(at, *id).unwrap();
        }
    }

    fn call(g: &mut Guest, key: u32, buffer: u32) -> (CpuAbi, Option<TransferAbi>) {
        for (k, w) in [RETURN, key, buffer].into_iter().enumerate() {
            g.set_u32(SP + 4 * k as u32, w).unwrap();
        }
        let mut c = CpuAbi {
            esp: SP,
            eax: 0x1111,
            ecx: 0x2222,
            ..CpuAbi::default()
        };
        let t = level_child_live(&mut c, g).unwrap();
        (c, t)
    }

    /// The faces of the box `-1..=1`, their keys.
    fn box_keys() -> Vec<u32> {
        let planes = vec![
            [1., 0., 0., 1.],
            [-1., 0., 0., 1.],
            [0., 1., 0., 1.],
            [0., -1., 0., 1.],
            [0., 0., 1., 1.],
            [0., 0., -1., 1.],
        ];
        sim_collision::hulls::publish(vec![Hull { planes }]);
        let mut keys = Vec::new();
        live_faces::overlapping([-2.; 3], [2.; 3], &mut keys);
        keys
    }

    fn up_key(keys: &[u32]) -> u32 {
        *keys
            .iter()
            .find(|&&k| matches!(live_faces::face(k), Lookup::Live(f) if f.plane[2] > 0.99))
            .unwrap()
    }

    fn words(g: &Guest, at: u32, n: u32) -> Vec<u32> {
        (0..n).map(|i| g.u32(at + 4 * i).unwrap()).collect()
    }

    /// [`level_child_on`] on a wide map whose collidables are `geo`.
    fn call_wide(g: &mut Guest, geo: &StructureGeo, key: u32, buffer: u32) -> (CpuAbi, Option<TransferAbi>) {
        for (k, w) in [RETURN, key, buffer].into_iter().enumerate() {
            g.set_u32(SP + 4 * k as u32, w).unwrap();
        }
        let mut c = CpuAbi {
            esp: SP,
            eax: 0x1111,
            ecx: 0x2222,
            ..CpuAbi::default()
        };
        let t = level_child_on(&mut c, g, Some(geo)).unwrap();
        (c, t)
    }

    #[test]
    fn on_a_wide_map_a_type_7_key_is_answered_and_the_getter_never_runs() {
        let geo = wide_keys::tests::level();
        let mut g = guest();
        let key = sim_collision::wide_level::physics::pack(0x1_0002).unwrap();
        let (c, t) = call_wide(&mut g, &geo, key, SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp, c.ecx), (SHAPE, SP + 12, 0x2222));
        assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
        assert_eq!((g.u32(SHAPE + 0x10).unwrap(), g.u32(SHAPE + 0x14).unwrap()), (key, 3));
        assert_eq!(g.u32(SHAPE + 0x08).unwrap(), 0, "no tail");
        // A null buffer gets nothing, and the call still returns.
        let (c, t) = call_wide(&mut g, &geo, key, 0);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (0, SP + 12));
        // A stale live key: the empty shape, answered here.
        let mut g = guest();
        let (_, t) = call_wide(&mut g, &geo, live_faces::key(0xfff0, 3), SHAPE);
        assert!(t.is_some());
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
    }

    #[test]
    #[should_panic(expected = "type 1, on a wide map")]
    fn on_a_wide_map_a_type_1_key_is_a_gap_and_not_the_lifted_getter() {
        let geo = wide_keys::tests::level();
        call_wide(&mut guest(), &geo, 1 << 29 | 3, SHAPE);
    }

    #[test]
    fn a_type_1_key_is_declined_and_nothing_is_written() {
        let mut g = guest();
        let (c, t) = call(&mut g, 1 << 29 | 3, SHAPE);
        assert!(t.is_none());
        assert_eq!((c.esp, c.eax), (SP, 0x1111));
        assert_eq!(words(&g, SHAPE, 4), [SENTINEL; 4]);
    }

    #[test]
    fn a_live_key_writes_the_polygon_and_pops_its_two_words() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let (c, t) = call(&mut g, key, SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp, c.ecx), (SHAPE, SP + 12, 0x2222));
        assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
        assert_eq!(g.u32(SHAPE + 0x10).unwrap(), key);
        assert_eq!(g.u32(SHAPE + 0x08).unwrap(), 0, "no tail");
        assert_eq!(g.u32(SHAPE + 0x14).unwrap(), 4);
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24, "row 0, flag byte 0");
        assert_eq!(g.u32(SHAPE + 0x1c).unwrap(), u32::MAX);
        assert_eq!(g.u32(SHAPE + 0x2c).unwrap(), FEATURE_BITS);
    }

    /// What `+0x18` holds after a call, and the declined count it moved.
    fn answer(g: &mut Guest) -> (u32, u64) {
        let key = up_key(&box_keys());
        let before = live_faces::stats().declined;
        call(g, key, SHAPE);
        (g.u32(SHAPE).unwrap(), live_faces::stats().declined - before)
    }

    #[test]
    fn the_first_valid_row_is_the_material_and_the_flag_byte_stays_clear() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        material_table(&mut g, &[0xffff, 0x8001, 100, 5, 6]);
        let (first, declined) = answer(&mut g);
        assert_eq!((first, declined), (POLYGON_VTABLE, 0));
        // Row 3 in the low half, flag byte (`+0x1a`) 0 so `0x08` and `0x20`
        // (unchecked table reads in retail) are clear, type byte 1.
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24 | 3);
        assert_eq!(g.u32(SHAPE + 0x18).unwrap() >> 16 & 0xff, 0);
    }

    /// The kept answer is the scan's: asked again it is the same row, a moved
    /// table or a new preferred id is scanned again, and a row that no
    /// longer holds the id it was chosen for is scanned again.
    #[test]
    fn the_kept_material_row_is_the_scans_answer() {
        let mut g = guest();
        material_table(&mut g, &[0xffff, 5, 6, 9]);
        let key = |g: &Guest| MaterialKey {
            structure: STRUCTURE,
            count: g.u32(STRUCTURE + layout::STRUCTURE_MATERIAL_COUNT).unwrap() as i32,
            table: g.u32(STRUCTURE + layout::STRUCTURE_MATERIALS).unwrap(),
            globals: GLOBALS_COUNT as i32,
            preferred: g.u16(DEFAULT_MATERIAL).unwrap() as i16,
        };
        assert_eq!(material_row(&g), Some(1));
        assert_eq!(material_row(&g), material_row_scan(&g, key(&g)));
        g.set_u16(DEFAULT_MATERIAL, 9).unwrap();
        assert_eq!(material_row(&g), Some(3), "a new preferred id");
        g.set_u16(TABLE + 3 * layout::STRUCTURE_MATERIAL_ROW + layout::STRUCTURE_MATERIAL_ID, 0xffff).unwrap();
        assert_eq!(material_row(&g), Some(1), "the kept row changed");
        assert_eq!(material_row(&g), material_row_scan(&g, key(&g)));
        let moved = TABLE + 0x80;
        g.set_u32(STRUCTURE + layout::STRUCTURE_MATERIALS, moved).unwrap();
        assert_eq!(material_row(&g), material_row_scan(&g, key(&g)), "a moved table");
    }

    #[test]
    fn the_preferred_id_wins_over_an_earlier_valid_row() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        material_table(&mut g, &[5, 6, 9, 7]);
        g.set_u16(DEFAULT_MATERIAL, 9).unwrap();
        answer(&mut g);
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24 | 2);
    }

    #[test]
    fn an_empty_or_all_invalid_table_gives_the_empty_shape_and_one_declined() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        for ids in [&[][..], &[0xffff, 0x8000, 100, 200][..]] {
            let mut g = guest();
            material_table(&mut g, ids);
            let key = up_key(&box_keys());
            let before = live_faces::stats().declined;
            let (c, t) = call(&mut g, key, SHAPE);
            assert_eq!(t.unwrap().target_pc, RETURN);
            assert_eq!((c.eax, c.esp), (SHAPE, SP + 12));
            assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
            assert_eq!(live_faces::stats().declined - before, 1);
        }
    }

    #[test]
    fn a_stale_key_writes_the_empty_shape() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        sim_collision::hulls::publish(Vec::new());
        let (c, t) = call(&mut g, key, SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (SHAPE, SP + 12));
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
        assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
        assert_eq!(g.u32(SHAPE + 8).unwrap(), 0);
        assert_eq!(g.u32(SHAPE + 0x20).unwrap(), SENTINEL);
        // A type 6 key that never named a face is as stale.
        let (_, t) = call(&mut g, live_faces::key(0xfff0, 3), SHAPE);
        assert!(t.is_some());
    }

    #[test]
    fn a_null_buffer_writes_nothing() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let (c, t) = call(&mut g, key, 0);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (0, SP + 12));
        assert_eq!(words(&g, SHAPE, 4), [SENTINEL; 4]);
    }

    /// The square `ring` as a structure surface (surface 1 on the left of
    /// every edge, no material, no flags) the retail builder walks.
    fn surface_of(g: &mut Guest, ring: &[[f32; 3]]) {
        let n = ring.len() as u32;
        for (at, v) in [
            (BSP + structure::BSP_SURFACES, SURFACES),
            (BSP + structure::BSP_EDGES, EDGES),
            (BSP + structure::BSP_VERTICES, VERTICES),
        ] {
            g.set_u32(at, v).unwrap();
        }
        // Surface 1: first edge 0; flags byte 0, material half 0xffff.
        g.set_u32(SURFACES + 8, 0).unwrap();
        g.set_u32(SURFACES + 12, 0xffff_0000).unwrap();
        for i in 0..n {
            let at = EDGES + 12 * i;
            let next = (i + 1) % n;
            g.set_u32(at, i | next << 16).unwrap();
            g.set_u32(at + 4, next | 0x9 << 16).unwrap();
            g.set_u32(at + 8, 1 | 7 << 16).unwrap();
        }
        for (i, p) in ring.iter().enumerate() {
            for (k, x) in p.iter().enumerate() {
                g.set_u32(VERTICES + 16 * i as u32 + 4 * k as u32, x.to_bits())
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_live_polygon_has_the_vertices_the_builder_gives_the_same_corners() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let Lookup::Live(face) = live_faces::face(key) else {
            panic!("live")
        };
        surface_of(&mut g, &face.ring);
        {
            let view = View(&g);
            let mut j = Journal::new(&view);
            let a = Args {
                shape: OTHER,
                transform: 0,
                bsp: BSP,
                flag: 1,
                owner: u32::MAX,
                surface: 1,
                tail: key,
            };
            assert_eq!(structure::build(&mut j, &a, simd::MXCSR_DEFAULT), Ok(4));
            for (at, v) in j.finish() {
                g.set_u32(at, v).unwrap();
            }
        }
        // The builders keep the shape's half-word at `+4`; start both alike.
        g.set_u32(SHAPE + 4, 0).unwrap();
        call(&mut g, key, SHAPE);
        let (live, level) = (words(&g, SHAPE, 0x18), words(&g, OTHER, 0x18));
        // Every word but the tail (`+0x08`), the key there and none here,
        // the surface word (`+0x10`), which holds the surface number there
        // and the key here, and the material half-word of `+0x18`: the
        // surface's own there, the table's valid row here.
        for i in (0..0x18).filter(|&i| i != 2 && i != 4) {
            let mask = if i == 6 { 0xffff_0000 } else { u32::MAX };
            assert_eq!(live[i] & mask, level[i] & mask, "word {i:#x}");
        }
        assert_eq!((live[2], level[2]), (0, key), "the tail");
        assert_eq!((live[6] & 0xffff, level[6] & 0xffff), (0, 0xffff));
        // Counter-clockwise seen from outside: the first corners' normal is
        // the face's.
        let v = |i: u32| {
            [0, 1, 2].map(|k| f32::from_bits(g.u32(SHAPE + 0x20 + 16 * i + 4 * k).unwrap()))
        };
        let (a, b, d) = (v(0), v(1), v(2));
        let (e1, e2) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [d[0] - a[0], d[1] - a[1], d[2] - a[2]],
        );
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let p = face.plane;
        assert!(
            n[0] * p[0] + n[1] * p[1] + n[2] * p[2] > 0.0,
            "{n:?} against {p:?}"
        );
    }

    /// What Halo's cast collector `0x001822f0` reads for a polygon's tail
    /// (`+0x08`; `0x001824d3` to `0x00182524`, and `0x00182641`): nothing for
    /// 0, a surface row of the structure BSP for type 1, and for every other
    /// type an instance row and a surface row of its definition, unbounded.
    #[derive(Debug, PartialEq)]
    enum TailRead {
        Nothing,
        Structure { surface: u32 },
        Instance { instance: u32, surface: u32 },
    }

    fn tail_read(tail: u32) -> TailRead {
        let (low, surface) = (tail & 0xffff, tail >> 16 & 0x1fff);
        match tail {
            0 => TailRead::Nothing,
            _ if tail >> 29 == 1 => TailRead::Structure { surface: low },
            _ => TailRead::Instance { instance: low, surface },
        }
    }

    /// `0x001ee410` for a polygon of the structure (owner `-1` at `+0x1c`,
    /// a row at `+0x18` that is not `0xffff`): the global id of the row in
    /// the active structure's material table.
    fn getter_material(g: &Guest, shape: u32) -> u16 {
        assert_eq!(g.u32(shape + 0x1c).unwrap(), u32::MAX, "the structure's");
        let row = g.u16(shape + 0x18).unwrap();
        assert_ne!(row, 0xffff, "a row");
        let structure = g.u32(layout::ACTIVE_STRUCTURE).unwrap();
        let table = g.u32(structure + layout::STRUCTURE_MATERIALS).unwrap();
        let at = table + u32::from(row) * layout::STRUCTURE_MATERIAL_ROW + layout::STRUCTURE_MATERIAL_ID;
        g.u16(at).unwrap()
    }

    #[test]
    fn a_hull_faces_polygon_gives_the_cast_collector_no_tail_and_a_valid_material() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        material_table(&mut g, &[0xffff, 100, 9]);
        let key = up_key(&box_keys());
        // The key as the tail is an instance (the slot) and a surface of its
        // definition (the generation): another surface's plane.
        let slot = key & 0xffff;
        assert_eq!(tail_read(1 << 29 | 3), TailRead::Structure { surface: 3 }, "retail's type 1 child");
        assert!(matches!(tail_read(key), TailRead::Instance { instance, .. } if instance == slot));
        call(&mut g, key, SHAPE);
        assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
        assert_eq!(tail_read(g.u32(SHAPE + 0x08).unwrap()), TailRead::Nothing);
        assert_eq!(g.u32(SHAPE + 0x10).unwrap(), key, "the surface word keeps the key");
        assert_eq!(getter_material(&g, SHAPE), 9, "the first valid row's id");
        // No surface flag: `0x08` and `0x20` are what send the contact's
        // readers (`0x001da550`, `0x001d87b0`) to the key and surface word.
        assert_eq!(g.u8(SHAPE + 0x1a).unwrap(), 0);
        sim_collision::hulls::publish(Vec::new());
    }

    #[test]
    fn a_patch_triangles_polygon_gives_the_cast_collector_no_tail() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        sim_collision::hulls::publish(Vec::new());
        sim_collision::patches::publish(vec![bent_patch(8)]);
        let mut keys = Vec::new();
        live_faces::overlapping([0.1, 0.1, 0.0], [0.2, 0.2, 2.0], &mut keys);
        assert_eq!(keys.len(), 2);
        for key in keys {
            // The key as the tail: bit 28 lands in the surface number, so the
            // surface is at or past row 0x1000 (8 bytes a row: the read at
            // `0x8000` of the lab's fault, the table being null).
            let TailRead::Instance { surface, .. } = tail_read(key) else {
                panic!("a type 6 key is not type 1: {key:#010x}")
            };
            assert!(surface >= 0x1000, "{surface:#x}");
            let mut g = guest();
            call(&mut g, key, SHAPE);
            assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
            assert_eq!(g.u32(SHAPE + 0x14).unwrap(), 3);
            assert_eq!(tail_read(g.u32(SHAPE + 0x08).unwrap()), TailRead::Nothing);
            assert_eq!(g.u32(SHAPE + 0x10).unwrap(), key);
            assert_eq!(getter_material(&g, SHAPE), 7);
            assert_eq!(g.u8(SHAPE + 0x1a).unwrap(), 0);
        }
        sim_collision::patches::publish(Vec::new());
    }

    /// A patch at lattice cell `[0, 0]`, every sample at 1 wu but sample
    /// `(1, 1)`, `bump` 1/512 wu higher: cell 0 is two triangles.
    fn bent_patch(bump: u16) -> std::sync::Arc<sim_collision::patches::Grid> {
        let mut heights = vec![512u16; 65 * 65];
        heights[65 + 1] += bump;
        std::sync::Arc::new(sim_collision::patches::Grid::new([0, 0], 0, heights, [0; 64]).unwrap())
    }

    #[test]
    fn a_patch_key_writes_a_three_corner_polygon_and_a_stale_one_the_empty_shape() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        sim_collision::hulls::publish(Vec::new());
        sim_collision::patches::publish(vec![bent_patch(8)]);
        let mut keys = Vec::new();
        live_faces::overlapping([0.1, 0.1, 0.0], [0.2, 0.2, 2.0], &mut keys);
        assert_eq!(keys.len(), 2, "a bent cell is two triangles");
        assert!(keys.iter().all(|k| k & live_faces::PATCH_BIT != 0));
        let mut g = guest();
        let (c, t) = call(&mut g, keys[0], SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (SHAPE, SP + 12));
        assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
        assert_eq!(g.u32(SHAPE + 0x10).unwrap(), keys[0]);
        assert_eq!(g.u32(SHAPE + 0x14).unwrap(), 3, "three corners");
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24, "row 0, flag byte 0");

        // The patch is edited: the slot is kept and the key goes stale.
        sim_collision::patches::publish(vec![bent_patch(9)]);
        let before = live_faces::stats().stale;
        let mut g = guest();
        let (c, t) = call(&mut g, keys[0], SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (SHAPE, SP + 12));
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
        assert_eq!(live_faces::stats().stale - before, 1, "counted stale");
        sim_collision::patches::publish(Vec::new());
    }
}
