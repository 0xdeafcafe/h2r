//! `x::coll`: collision (`0x11b....`), as the AI calls it.
//!
//! The lookups in the level's structure (a point's leaf and cluster, a cluster's flags and planes,
//! the cluster matrix) and the sphere and segment tests on their arguments read no actor, object or
//! random word, so they go through [`super::call_level`]: no store moves around them.

use super::{call, call_level, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// Where a point is in the level: a leaf (none when outside), a cluster and a bsp.
#[derive(Clone, Copy)]
pub struct Location {
    pub leaf: u32,
    pub cluster: i16,
    pub bsp: i16,
}

/// `11bed0` (`esi` a pointer to two words, written: the leaf, then the cluster and bsp; `edx` a
/// pointer to the point's three floats): the point's location. With no bsp loaded (`[0x4686c4]` is
/// -1) the callee is not called and the location is none, -1, -1.
pub async fn scenario_location_from_point(cx: &mut AiCx<'_>, point: [f32; 3]) -> Location {
    if cx.ai.word_4686c4 == -1 {
        return Location { leaf: u32::MAX, cluster: -1, bsp: -1 };
    }
    let bits = point.map(f32::to_bits);
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 2])), Some(Mem::new(Slot::Reg(Reg::Edx), &bits))];
    call_level(cx, 0x11bed0, &[], &[], &mut mem).await;
    let out = mem[0].as_ref().expect("the block comes back");
    Location { leaf: out.words[0], cluster: out.words[1] as u16 as i16, bsp: (out.words[1] >> 16) as u16 as i16 }
}

/// `11e5e0` (`eax` a sphere's centre, `ecx` a ray's origin, `edx` the ray's direction: three floats
/// each, read; stack 0 the radius): whether the ray from the origin along the direction meets
/// the sphere within its length (`al`).
pub async fn fast_vector_intersects_sphere(cx: &mut AiCx<'_>, centre: [f32; 3], origin: [f32; 3], direction: [f32; 3], radius: f32) -> bool {
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), centre),
        vec3(Slot::Reg(Reg::Ecx), origin),
        vec3(Slot::Reg(Reg::Edx), direction),
    ];
    call_level(cx, 0x11e5e0, &[], &[radius.to_bits()], &mut mem).await.eax as u8 != 0
}

/// `11ea30` (`ecx` and `edx` the origin and the direction of the first segment, `edi` and `esi`
/// those of the second: three floats each, read; stack 0 the radius): whether the two segments
/// pass within the radius of each other (`al`).
pub async fn vector_intersects_pill3d(
    cx: &mut AiCx<'_>,
    first_origin: [f32; 3],
    first_direction: [f32; 3],
    second_origin: [f32; 3],
    second_direction: [f32; 3],
    radius: f32,
) -> bool {
    let mut mem = [
        vec3(Slot::Reg(Reg::Ecx), first_origin),
        vec3(Slot::Reg(Reg::Edx), first_direction),
        vec3(Slot::Reg(Reg::Edi), second_origin),
        vec3(Slot::Reg(Reg::Esi), second_direction),
    ];
    call_level(cx, 0x11ea30, &[], &[radius.to_bits()], &mut mem).await.eax as u8 != 0
}

/// `1697c0` (stack 0 the test flags, stack 1 and 2 pointers to the origin and the vector, stack 3
/// an object to pass through, stack 4 a second (all ones), stack 5 a pointer to the result): the
/// collision test along a vector against the level and objects; `al` is whether it hit. The result
/// record (`0x5c` bytes the callee writes) is not read by the AI, so it stays in the block. The
/// caller sets the word at the result's `+0x24` to `0xffff` first, as `1c9290` does.
pub async fn collision_test_vector(cx: &mut AiCx<'_>, flags: u32, origin: [f32; 3], vector: [f32; 3], pass: u32) -> bool {
    let mut result = [0u32; 24];
    result[9] = 0xffff;
    let mut mem = [
        vec3(Slot::Stack(1), origin),
        vec3(Slot::Stack(2), vector),
        Some(Mem::new(Slot::Stack(5), &result)),
    ];
    call_mem(cx, 0x1697c0, &[], &[flags, 0, 0, pass, u32::MAX, 0], &mut mem).await.eax as u8 != 0
}

/// `11bf30` (`eax` a pointer to a location: the leaf word, then the cluster and bsp words, read): whether
/// the location's cluster has the flag of its sound environment: the first bit of the tag its
/// cluster's environment block names (`al`).
pub async fn scenario_location_deafening(cx: &mut AiCx<'_>, location: Location) -> bool {
    let words = [location.leaf, u32::from(location.cluster as u16) | (u32::from(location.bsp as u16) << 16)];
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &words))];
    call_level(cx, 0x11bf30, &[], &[], &mut mem).await.eax as u8 != 0
}

/// `11c120` (`ecx` a pointer to a location: the leaf word, then the cluster and bsp words, read;
/// `edi` a pointer to a point of three floats, read; stack 0 a pointer to write the plane's word to, or
/// none): whether the point is behind the plane of the location's cluster (`al`).
pub async fn scenario_location_underwater(cx: &mut AiCx<'_>, location: Location, point: [f32; 3], flag: u32) -> bool {
    let words = [location.leaf, u32::from(location.cluster as u16) | (u32::from(location.bsp as u16) << 16)];
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &words)), vec3(Slot::Reg(Reg::Edi), point)];
    call_level(cx, 0x11c120, &[], &[flag], &mut mem).await.eax as u8 != 0
}

/// `1697c0` as [`collision_test_vector`], the whole result record (`0x5c` bytes, 23 words) in and out: `26d100` reads its `+8`
/// (the point), `+0x3c`, `+0x40`, `+0x48` and `+0x50`. The caller presets the record.
pub async fn f1697c0_record(
    cx: &mut AiCx<'_>,
    flags: u32,
    origin: [f32; 3],
    vector: [f32; 3],
    pass: u32,
    record: &mut [u32; 24],
) -> bool {
    let mut mem = [vec3(Slot::Stack(1), origin), vec3(Slot::Stack(2), vector), Some(Mem::new(Slot::Stack(5), &record[..]))];
    let hit = call_mem(cx, 0x1697c0, &[], &[flags, 0, 0, pass, u32::MAX, 0], &mut mem).await.eax as u8 != 0;
    record.copy_from_slice(&mem[2].as_ref().expect("the block comes back").words);
    hit
}

/// `1fa3a0` (`eax` and `ecx` two words, stack 0 and 1 two words, stack 2 a pointer to a point of three floats,
/// read): the structure bsp's cluster word for a hit of `1697c0` (its record's `+0x3c`, `+0x40`, `+0x50`, `+0x48`
/// and the point the vector started at); all ones for none.
pub async fn collision_surface_get_sector(cx: &mut AiCx<'_>, a: u32, b: u32, s0: u32, s1: u32, point: [f32; 3]) -> u32 {
    let mut mem = [vec3(Slot::Stack(2), point)];
    call_mem(cx, 0x1fa3a0, &[(Reg::Eax, a), (Reg::Ecx, b)], &[s0, s1, 0], &mut mem).await.eax
}

/// `210310` (`eax` a word, `ecx` an object): the sector word of the object's region for the word, `0xffff` for none (`ax`).
pub async fn ai_reference_frame_get(cx: &mut AiCx<'_>, word: u32, object: u32) -> u16 {
    call(cx, 0x210310, &[(Reg::Eax, word), (Reg::Ecx, object)], &[]).await.eax as u16
}

/// What `1697c0` leaves in its result record that the AI reads: the fraction of the vector the hit
/// is at (`+4`) and the object it hit (`+0x40`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub fraction: f32,
    pub object: u32,
}

/// `1697c0` as [`collision_test_vector`], with the fields of its result record `1c8df0` reads: `None` when it did not hit.
pub async fn f1697c0_hit(cx: &mut AiCx<'_>, flags: u32, origin: [f32; 3], vector: [f32; 3], pass: u32) -> Option<Hit> {
    let mut result = [0u32; 24];
    result[9] = 0xffff;
    let mut mem = [
        vec3(Slot::Stack(1), origin),
        vec3(Slot::Stack(2), vector),
        Some(Mem::new(Slot::Stack(5), &result)),
    ];
    let hit = call_mem(cx, 0x1697c0, &[], &[flags, 0, 0, pass, u32::MAX, 0], &mut mem).await.eax as u8 != 0;
    let out = mem[2].as_ref().expect("the block comes back");
    hit.then(|| Hit { fraction: f32::from_bits(out.words[1]), object: out.words[16] })
}

/// `16a040` (`eax` the start, `ecx` the end: three floats each, read; `edx` the object to pass, none
/// here; stack 0 the test flags, stack 1 a second object to pass, stack 2 the result record): the
/// collision test from the start to the end (`COLLISION_SEGMENT_QUERY`), which builds the vector and
/// calls `1697c0`; the fields of the result `1c8df0` reads when it hit.
pub async fn collision_test_line(cx: &mut AiCx<'_>, start: [f32; 3], end: [f32; 3], flags: u32, pass: u32) -> Option<Hit> {
    let mut result = [0u32; 24];
    result[9] = 0xffff;
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), start),
        vec3(Slot::Reg(Reg::Ecx), end),
        Some(Mem::new(Slot::Stack(2), &result)),
    ];
    let hit = call_mem(cx, 0x16a040, &[(Reg::Edx, u32::MAX)], &[flags, pass, 0], &mut mem).await.eax as u8 != 0;
    let out = mem[2].as_ref().expect("the block comes back");
    hit.then(|| Hit { fraction: f32::from_bits(out.words[1]), object: out.words[16] })
}

/// `11c010` (`ecx` a cluster, stack 0 a second cluster): whether the cluster matrix of the structure bsp has the
/// bit for the pair (`COLLISION_CLUSTER_MATRIX_BIT`; `al`).
pub async fn scenario_test_pvs(cx: &mut AiCx<'_>, column: i16, row: i16) -> bool {
    call_level(cx, 0x11c010, &[(Reg::Ecx, column as u32)], &[row as u32], &mut []).await.eax as u8 != 0
}

/// `14a280` (`eax` the start node 0, `ecx` the collision tree `[0x4e0340]`, `edx` a pointer to a point of three
/// floats, read): the leaf of the structure bsp the point is in, none (`u32::MAX`) when it is in none.
pub async fn bsp3d_test_point(cx: &mut AiCx<'_>, point: [f32; 3]) -> u32 {
    let tree = cx.mem_u32(0x004e_0340);
    let mut mem = [vec3(Slot::Reg(Reg::Edx), point)];
    call_level(cx, 0x14a280, &[(Reg::Eax, 0), (Reg::Ecx, tree)], &[], &mut mem).await.eax
}

/// The cluster word of a leaf: the first word of the leaf's eight bytes in the table at `+0x30` of the structure
/// bsp (`[0x4e0348]`), as `1fa7f0`'s callers read it (`26d9c0`). None is `0xffff`.
pub fn bsp_leaf_cluster(cx: &mut AiCx<'_>, leaf: u32) -> u16 {
    let bsp = cx.mem_u32(0x004e_0348);
    let table = cx.mem_u32(bsp.wrapping_add(0x30));
    let mut word = [0u8; 2];
    cx.mem_read(table.wrapping_add(leaf.wrapping_mul(8)), &mut word);
    u16::from_le_bytes(word)
}

/// `14a280` as [`bsp3d_test_point`], from a given node and table (`eax` a node word, `ecx` a bsp's node table, `edx` a pointer to three floats, read): walks the table from
/// the node to the leaf the point falls in; the leaf's index, all ones when it is in none.
pub async fn f14a280_in(cx: &mut AiCx<'_>, node: u32, table: u32, point: [f32; 3]) -> u32 {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edx), &point))];
    call_level(cx, 0x14a280, &[(Reg::Eax, node), (Reg::Ecx, table)], &[], &mut mem).await.eax
}
