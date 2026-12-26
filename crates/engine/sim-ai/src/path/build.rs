//! Path build, first half (lane 12): `26f150` to `270640`, less the head's `26f3f0` and `270400`
//! ([`super::head`]) (docs/engine/sim-ai/ai-boundary.md, "Lanes for B", row 12). The ground movement hints of the
//! range (`26f2d0` to `270130`) are [`super::hints`].
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `26f150` | [`ai_hint_test_jump`] | whether a point's height is within the kind's limit of another's, then the retail reach test of each pair |
//! | `26f290` | [`ai_hint_get_jump_velocity`] | the kind's limit from the globals' table |
//! | `26f2d0` to `270130` | [`super::hints`] | the vault, mount and hoist markers, their bands and pickers |
//! | `270240`, `2702a0` | [`ai_hint_find_root_entry_matrix`], [`ai_hint_find_pill_entry_point`] | the frame of a unit's node for a point, and one frame in another's |
//! | `270590`, `2705c0` | [`path_input_set_start`], [`path_input_set_attractor`] | a leg's fields |
//! | `270600` | [`path_error_info_contains_link`] | whether a set holds a key |
//! | `270640` | [`path_state_approach_point`] | where a request's legs stop being walkable |
//!
//! The actor, the path state and the unit's tag block are the guest's data until their writers are ported, so the
//! functions read and write them where they are ([`super::gm`]), as the head does.
//!
//! `270240` takes `esi` too, the origin its callers hold there (`1420f0` reads it); `2702a0` passes its fifth stack word.

// A comparison written `!ja(a, b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::cmp::Ordering;

use sim_core::det;

use super::gm::{actor_at, r16, r32, rf, rv3, w8, w32};
use super::hints::globals_row;
use crate::cx::AiCx;
use super::state::{self as st, NONE};
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::x::path as xp;
use crate::x::path_build as xb;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26f150, "path::build::ai_hint_test_jump"),
    (0x26f290, "path::build::ai_hint_get_jump_velocity"),
    (0x26f2d0, "path::hints::hoist_range_valid"),
    (0x26f360, "path::hints::vault_range_valid"),
    (0x26f8f0, "path::hints::HintMarker::faces_up"),
    (0x26f930, "path::hints::gather"),
    (0x26f990, "path::hints::find_vault_marker"),
    (0x26fbf0, "path::hints::gather"),
    (0x26fc80, "path::hints::find_mount_marker"),
    (0x26fe20, "path::hints::gather"),
    (0x26fe90, "path::hints::find_hoist_marker"),
    (0x270130, "path::hints::HintMarker::closest_point"),
    (0x270240, "path::build::ai_hint_find_root_entry_matrix"),
    (0x2702a0, "path::build::ai_hint_find_pill_entry_point"),
    (0x270590, "path::build::path_input_set_start"),
    (0x2705c0, "path::build::path_input_set_attractor"),
    (0x270600, "path::build::path_error_info_contains_link"),
    (0x270640, "path::build::path_state_approach_point"),
];

/// Functions of this module called from outside the AI: `270640` reads the path state's records
/// ([`super::state`]), which only the ports hold past retail's limits.
pub const ENTRIES: &[Entry] =
    &[Entry::new(0x270640, Sig::new(&[Reg::Eax], 4, RetKind::Al), thunk_path_state_approach_point).replaces_guest().reads_no_tags()];

/// `270640`.
fn thunk_path_state_approach_point<'a>(
    cx: &'a mut AiCx<'_>,
    a: &'a Args,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::al(path_state_approach_point(cx, a.eax(), a.stack(0), a.stack(1), a.stack(2), a.stack(3)).await) })
}

/// `comiss a, b; ja`.
fn ja(a: f32, b: f32) -> bool {
    det::comiss(a.to_bits(), b.to_bits()) == Some(Ordering::Greater)
}

/// The globals' row (`[[0x4e034c] + 0xcc]`, [`globals_row`]) when the kind is one of its 0 to 5.
fn table_at(cx: &mut AiCx<'_>, kind: i16) -> Option<u32> {
    if !(0..6).contains(&kind) {
        return None;
    }
    globals_row(cx)
}

/// `26f290` (`cx` a kind): the kind's number at `+0x80` of the table `[[0x4e034c] + 0xcc]`, or zero when the table, the
/// kind or the count says there is none.
pub fn ai_hint_get_jump_velocity(cx: &mut AiCx<'_>, kind: i16) -> f32 {
    match table_at(cx, kind) {
        Some(table) => rf(cx, table.wrapping_add((i32::from(kind) * 4) as u32).wrapping_add(0x80)),
        None => 0.0,
    }
}

/// `26f150` (`ax` a kind, `ecx` and stack 0 two points, `ebx` and stack 1 two points or 0): whether the heights allow the
/// pair. The heights are the points' third words. When the first of the second pair is above the other, or the stack-0
/// point is above the `ecx` one, the kind's band (`+0x98` of its table row) is held to the difference: a band that is not
/// zero ends the call with no unless it is above the larger difference. Then `fa1a0` tests the `ecx` point to the
/// stack-0 point under the kind's limit (`+0x80`), and when both of the second pair are present, the pair too. `al` is
/// the last test's.
pub async fn ai_hint_test_jump(cx: &mut AiCx<'_>, kind: i16, p1: u32, q1: u32, p2: u32, q2: u32) -> bool {
    let limit = ai_hint_get_jump_velocity(cx, kind);
    let (p1z, p2z) = (rf(cx, p1 + 8), rf(cx, p2 + 8));
    let both = q1 != 0 && q2 != 0;
    let mut gate = ja(p2z, p1z);
    if !gate && both {
        let (q1z, q2z) = (rf(cx, q1 + 8), rf(cx, q2 + 8));
        gate = ja(q1z, q2z);
    }
    if gate {
        let band = match table_at(cx, kind) {
            Some(table) => rf(cx, table.wrapping_add((i32::from(kind) * 4) as u32).wrapping_add(0x98)),
            None => 0.0,
        };
        let mut rise = rf(cx, p2 + 8) - rf(cx, p1 + 8);
        if both {
            let other = rf(cx, q1 + 8) - rf(cx, q2 + 8);
            if !ja(rise, other) {
                rise = other;
            }
        }
        // `ucomiss band, 0; jnp`: taken when equal.
        let zero = det::comiss(band.to_bits(), 0) == Some(Ordering::Equal);
        if !zero && !ja(band, rise) {
            return false;
        }
    }
    let (a, b) = (rv3(cx, p1), rv3(cx, p2));
    if !xb::projectile_aim_ballistic(cx, a, b, limit).await {
        return false;
    }
    if !both {
        return true;
    }
    let (a, b) = (rv3(cx, q2), rv3(cx, q1));
    xb::projectile_aim_ballistic(cx, a, b, limit).await
}

/// Three words of the guest at `at`.
fn rw3(cx: &mut AiCx<'_>, at: u32) -> [u32; 3] {
    [r32(cx, at), r32(cx, at + 4), r32(cx, at + 8)]
}

/// `270240`'s frames: the frame of the unit's node `(a, b)` (`10f9b0`) composed (`142a60`) with the frame looking along the
/// point from the origin (`1420f0`), into `product`. Whether the node had a frame; `product` is left alone when not.
async fn frame_into(cx: &mut AiCx<'_>, a: u32, b: u32, origin: [u32; 3], unit: u32, point: [u32; 3], product: &mut [u32; xb::MATRIX]) -> bool {
    let Some(node) = xb::unit_animation_build_root_matrix_by_seat_and_state(cx, unit, a, b).await else {
        return false;
    };
    let up = r32(cx, 0x0046_87b0);
    let looking = xb::matrix4x3_from_point_and_vectors(cx, up, point, origin).await;
    xb::matrix4x3_multiply(cx, &looking, &node, product).await;
    true
}

/// `270240` (`edx` and `ecx` two words, `esi` a pointer to the origin, stack: the unit, a pointer to the point, a pointer
/// to the 13-word matrix out): the frame of the unit's node `(a, b)` looking along the point from the origin, into the
/// matrix. `al` is whether the node had a frame.
pub async fn ai_hint_find_root_entry_matrix(cx: &mut AiCx<'_>, a: u32, b: u32, origin: u32, unit: u32, point: u32, out: u32) -> bool {
    let mut product: [u32; xb::MATRIX] = std::array::from_fn(|i| r32(cx, out + 4 * i as u32));
    let (origin, point) = (rw3(cx, origin), rw3(cx, point));
    if !frame_into(cx, a, b, origin, unit, point, &mut product).await {
        return false;
    }
    for (i, w) in product.into_iter().enumerate() {
        w32(cx, out + 4 * i as u32, w);
    }
    true
}

/// `270240` over the origin and the point as values the caller holds (`270400`'s `p2` and `p1`): the 13-word matrix the frame
/// leaves, none when the unit's node has no frame (retail leaves the matrix it was given, which `270400` does not read then).
pub async fn f270240_at(cx: &mut AiCx<'_>, a: u32, b: u32, origin: [f32; 3], unit: u32, point: [f32; 3]) -> Option<[u32; xb::MATRIX]> {
    let mut product = [0u32; xb::MATRIX];
    frame_into(cx, a, b, origin.map(f32::to_bits), unit, point.map(f32::to_bits), &mut product).await.then_some(product)
}

/// `2702a0` (`eax` an actor's handle; stack: two words `a` and `b`, two words `c` and `d`, the origin pointer (`esi` of
/// `270240`), a pointer to the point, a vector out for the position, a vector out for the cast's point, a vector out for the
/// facing and a word out for the sector): the frame of the actor's unit node `(a, b)` (`270240`), and of `(c, d)` (`10f9b0`)
/// inverted (`141590`) and composed with the first (`142a60`). The second's position goes to the position out and its
/// first row to the facing out; when the cast's point or the sector is wanted, `26d100` casts from the position along the
/// up vector. `al` is whether both frames were there.
#[allow(clippy::too_many_arguments)]
pub async fn ai_hint_find_pill_entry_point(
    cx: &mut AiCx<'_>,
    handle: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    origin: u32,
    point: u32,
    position_to: u32,
    cast_to: u32,
    facing_to: u32,
    sector_to: u32,
) -> bool {
    let actor = actor_at(cx, handle);
    let unit = r32(cx, actor + 0x18);
    let mut node = [0u32; xb::MATRIX];
    let (origin, point) = (rw3(cx, origin), rw3(cx, point));
    if !frame_into(cx, a, b, origin, unit, point, &mut node).await {
        return false;
    }
    let Some(second) = xb::unit_animation_build_root_matrix_by_seat_and_state(cx, unit, c, d).await else {
        return false;
    };
    let inverse = xb::matrix4x3_inverse(cx, &second).await;
    let mut product = second;
    xb::matrix4x3_multiply(cx, &node, &inverse, &mut product).await;
    if position_to != 0 {
        for i in 0..3 {
            w32(cx, position_to + 4 * i as u32, product[10 + i]);
        }
    }
    if facing_to != 0 {
        for i in 0..3 {
            w32(cx, facing_to + 4 * i as u32, product[1 + i]);
        }
    }
    if cast_to != 0 || sector_to != 0 {
        let up = r32(cx, 0x0046_87b0);
        let sector = xp::f26d100(cx, up, cast_to, [product[10], product[11], product[12]]).await;
        if sector_to != 0 {
            w32(cx, sector_to, sector);
        }
    }
    true
}

/// `270590` (`eax` a four-word source, `ecx` a leg, stack 0 a word): marks the leg (`+0x10` is 1), copies the source to
/// `+0x14` and puts the word at `+0x24`.
pub fn path_input_set_start(cx: &mut AiCx<'_>, source: u32, leg: u32, word: u32) {
    w8(cx, leg + 0x10, 1);
    for i in 0..4 {
        let v = r32(cx, source + 4 * i);
        w32(cx, leg + 0x14 + 4 * i, v);
    }
    w32(cx, leg + 0x24, word);
}

/// `2705c0` (`eax` a leg, `ecx` a three-word source, `xmm0` a float, stack: a word, a float, a byte): marks the leg (`+0x28`
/// is 1), copies the source to `+0x2c`, and puts the float at `+0x3c`, the word at `+0x38`, the second float at `+0x40` and
/// the byte at `+0x44`.
pub fn path_input_set_attractor(cx: &mut AiCx<'_>, leg: u32, source: u32, first: f32, word: u32, second: f32, flag: u8) {
    w8(cx, leg + 0x28, 1);
    for i in 0..3 {
        let v = r32(cx, source + 4 * i);
        w32(cx, leg + 0x2c + 4 * i, v);
    }
    w32(cx, leg + 0x3c, first.to_bits());
    w32(cx, leg + 0x38, word);
    w32(cx, leg + 0x40, second.to_bits());
    w8(cx, leg + 0x44, flag);
}

/// Fields are requested only as far as the search needs them. In particular a
/// non-link entry has no link key and an unrelated key needs no active mask.
pub trait PathErrors {
    type Error;

    fn kind(&mut self, index: i16) -> Result<i16, Self::Error>;
    fn link(&mut self, index: i16) -> Result<u32, Self::Error>;
    fn active(&mut self, bit: u32) -> Result<i16, Self::Error>;
}

pub enum LinkSearch {
    Empty,
    Exhausted,
    Found(u32),
}

/// Distinguish an empty set from a search that visited entries. The signed
/// mask extends through the high half and bit numbers repeat every 32 entries.
pub fn active_link_bit<T: PathErrors>(errors: &mut T, count: i16, key: u32) -> Result<LinkSearch, T::Error> {
    if count <= 0 {
        return Ok(LinkSearch::Empty);
    }
    for index in 0..count {
        if errors.kind(index)? == -1 && errors.link(index)? == key {
            let bit = 1u32.wrapping_shl(index as u32);
            if errors.active(bit)? as u32 & bit != 0 {
                return Ok(LinkSearch::Found(bit));
            }
        }
    }
    Ok(LinkSearch::Exhausted)
}

struct ErrorSet<'a, 'b> {
    cx: &'a mut AiCx<'b>,
    base: u32,
}

impl PathErrors for ErrorSet<'_, '_> {
    type Error = std::convert::Infallible;

    fn kind(&mut self, index: i16) -> Result<i16, Self::Error> {
        Ok(r16(self.cx, self.base.wrapping_add(4 + index as u32 * 8)) as i16)
    }

    fn link(&mut self, index: i16) -> Result<u32, Self::Error> {
        Ok(r32(self.cx, self.base.wrapping_add(8 + index as u32 * 8)))
    }

    fn active(&mut self, _: u32) -> Result<i16, Self::Error> {
        Ok(r16(self.cx, self.base) as i16)
    }
}

/// Whether an active entry in the path error set holds this link.
pub fn path_error_info_contains_link(cx: &mut AiCx<'_>, set: u32, key: u32) -> bool {
    let count = r16(cx, set.wrapping_add(2)) as i16;
    let Ok(result) = active_link_bit(&mut ErrorSet { cx, base: set }, count, key);
    matches!(result, LinkSearch::Found(_))
}

/// `270640` (`eax` the path state; stack: a located point (a vector and its sector word at `+0xc`), a sector word, a byte
/// out, a four-word out; `ret 0x10`): from the state's record for the sector (`272700`), walks the records along their
/// `+2` links while they are in the point's sector and the trace to each record's point (`26c4e0`, from the point)
/// goes through. The byte is 1 and the out is the state's start (`+0x14`) when the walk reached the end of the list;
/// otherwise the byte is 0 and the out is the last record walked to (`+0x18`). `al` is whether the state had a record for
/// the sector. An entry that replaces the guest's body: its lifted caller is `1adff0`.
pub async fn path_state_approach_point(cx: &mut AiCx<'_>, state: u32, point: u32, sector: u32, reached_to: u32, out: u32) -> bool {
    let index = st::find(cx, state, sector);
    if index == NONE {
        return false;
    }
    let mut last = index;
    let mut next = st::parent(cx, state, last);
    while next != NONE {
        if r16(cx, point + 0xc) != st::r16_of(cx, state, next, 0x24) {
            break;
        }
        let tag = st::r32_of(cx, state, next, 8);
        let world = r32(cx, state + 0x8c);
        // `26c4e0` reads the record's point through its address.
        let to = st::stage(cx, state, next, 0) + 0x18;
        if xb::f26c4e0_at(cx, point, to, world, sector, tag, 0).await {
            break;
        }
        last = next;
        next = st::parent(cx, state, next);
    }
    if st::parent(cx, state, last) == NONE {
        w8(cx, reached_to, 1);
        for i in 0..4 {
            let v = r32(cx, state + 0x14 + 4 * i);
            w32(cx, out + 4 * i, v);
        }
    } else {
        w8(cx, reached_to, 0);
        for i in 0..4 {
            let v = st::r32_of(cx, state, last, 0x18 + 4 * i);
            w32(cx, out + 4 * i, v);
        }
    }
    true
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
