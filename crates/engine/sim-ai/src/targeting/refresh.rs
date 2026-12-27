//! Target refresh (lane 22): `262a30` to `264210`. What an actor keeps of the props it perceives, a step of the
//! actor update (`262ba0`): the sight cache and the scenario's positions (`262a30` to `262b40`), the walk over the
//! actor's prop references that moves each through its states (`262ba0`, with `263670` the per-reference timers),
//! the eight slots of tracked references (`263210`), whether the actor looks at a point (`263810`, with the angle
//! helpers `263740` and `263d70`), the actor's level (`263d30`) and a track's refresh (`264210`).
//!
//! Records are passed as their handles, as the plan page lays the wrappers out; the retail passes the record's
//! address, which names the same slot. The positions, the sight cache and the scenario are guest memory, read and
//! written through `AiCx::mem_*` as `props::third` does.

use sim_core::crt_qsort;
use sim_world::Handle;

use crate::actor_tail;
use crate::actors;
use crate::clumps::upkeep::{begin_marks, end_marks, mark};
use crate::cx::AiCx;
use crate::entry::Port;
use crate::firing_positions::{eval, sets};
use crate::fp;
use crate::l2::{self, NONE, rd8, rd16, rd_vec, rdf, wr16, wrf};
use crate::perception::{self, Eye};
use crate::perception_knowledge::{PerceptionLevels, perception_knowledge};
use crate::records::{Actor, Track};
use crate::seats;
use crate::x;

use super::actor_prop_state_refresh;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x262a30, "targeting::refresh::firing_position_get_owner"),
    (0x262a90, "targeting::refresh::firing_position_get_perch_entry"),
    (0x262af0, "targeting::refresh::firing_position_get_landing_point"),
    (0x262b40, "targeting::refresh::firing_position_ref_get_definition"),
    (0x262ba0, "targeting::refresh::actor_perception_update"),
    (0x2631f0, "targeting::refresh::perception_qsort_compare_tracks"),
    (0x263210, "targeting::refresh::actor_acknowledged_props_update"),
    (0x263670, "targeting::refresh::update_prop_timers"),
    (0x263740, "targeting::refresh::actor_visibility_test_frustum"),
    (0x263810, "targeting::refresh::actor_visibility_at_point"),
    (0x263d30, "targeting::refresh::actor_get_perception_knowledge"),
    (0x263d70, "targeting::refresh::actor_get_vision_distances"),
    (0x264210, "targeting::refresh::force_prop_position_refresh"),
];

/// Functions of this module called from outside the AI: none until the hooks lane marks them.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `[0x4e0350]`: the scenario.
const SCENARIO: u32 = 0x004e_0350;
/// `[0x557c6c]`: the sight cache.
const SIGHT_CACHE: u32 = 0x0055_7c6c;
/// The pointer global of the firing sets' array (`guest::at::FIRING_SETS`).
const FIRING_SETS: u32 = crate::guest::at::FIRING_SETS;
/// The firing set's positions start `0x44` into its record, `0x20` bytes each.
const SET_POSITIONS: u32 = 0x44;
const POSITION_BYTES: u32 = 0x20;

/// `[0x45dbc0]`: 1.0, `[0x45dbd8]`: 0.0.
const ONE: f32 = 1.0;
/// `[0x43ff08]`: 1.5, `[0x45dc00]`: 10.0, `[0x45e1f4]`: 0.33.
const SLOW_LIMIT: f32 = 1.5;
const FAST_LIMIT: f32 = 10.0;
const GRACE: f32 = f32::from_bits(0x3ea8_f5c3);
/// `[0x45dd1c]`: 0.7 and `[0x44ae90]`: 0.3, the shares of a character's reach the look scales by; `[0x44ae88]`: 0.8.
const SEVEN_TENTHS: f32 = f32::from_bits(0x3f33_3333);
const THREE_TENTHS: f32 = f32::from_bits(0x3e99_999a);
const EIGHT_TENTHS: f32 = f32::from_bits(0x3f4c_cccd);
/// `[0x445438]`: 3.5, the most a block's second rate is cut to.
const RATE_CAP: f32 = 3.5;
/// `[0x45e178]`: 0.0025, the squared length a view's offset must pass; `[0x45e174]`: 36.0, the squared distance
/// between the near and far looks.
const OFFSET_MIN: f32 = f32::from_bits(0x3b23_d70b);
const NEAR_SQUARED: f32 = 36.0;
/// `[0x45dcd4]`: pi / 6 and `[0x45dfe0]`: minus pi / 4, the bounds of the angle `263740` accepts.
const ANGLE_MAX: f32 = f32::from_bits(0x3f06_0a92);
const ANGLE_MIN: f32 = f32::from_bits(0xbf49_0fdb);

/// The words at `+2` of each perception kind's row of the table at `0x470f10` (what `262ba0` adds to a
/// reference's level each tick).
const KIND_ROWS2: [i16; 9] = [0, 5, 2, 5, 1, 1, 1, 1, 1];

/// The word at `+2` of the kind's row. An index outside the table is a named gap: it answers zero.
fn kind_row2(kind: i16, addr: u32) -> i16 {
    match usize::try_from(kind).ok().and_then(|k| KIND_ROWS2.get(k)) {
        Some(&r) => r,
        None => logging::gap!(0, "sim-ai gap: the perception-kind table beyond its nine rows: kind {kind} ({addr:#x})"),
    }
}

fn gf(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

fn gwords<const N: usize>(cx: &mut AiCx, at: u32) -> [u32; N] {
    std::array::from_fn(|i| cx.mem_u32(at.wrapping_add(4 * i as u32)))
}

fn wvec(cx: &mut AiCx, at: u32, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        cx.set_mem_u32(at.wrapping_add(4 * i as u32), f.to_bits());
    }
}

// ---------------------------------------------------------------------------------------------
// The sight cache and the positions
// ---------------------------------------------------------------------------------------------

/// `262a30` (stack 0 a position key; `ret 4`): the actor that holds the position in the sight cache (`13e2d0` of
/// `[0x557c6c]`, the element's data at `+0xc`, copied by the cache's data size into a word that starts as none),
/// none (all ones) when no element has the key.
pub async fn firing_position_get_owner(cx: &mut AiCx<'_>, position: u32) -> u32 {
    let cache = cx.mem_u32(SIGHT_CACHE);
    let found = x::cache::hash_table_find_internal(cx, cache, position).await;
    if found == 0 {
        return NONE;
    }
    let size = cx.mem_u32(cache.wrapping_add(0x28));
    let mut word = [0xffu8; 4];
    let n = size.min(4) as usize;
    cx.mem_read(found.wrapping_add(0xc), &mut word[..n]);
    u32::from_le_bytes(word)
}

/// `262b40` (stack 0 a position key; `ret 4`): where the position is, a guest pointer to its `0x20` bytes; zero when
/// there is none. A key with bit 31 set is a firing set's dynamic position (`26e030`: its set in the high word less
/// that bit, its index in the low word), whose pointer is into the guest's copy of the set (current from the last
/// crossing); any other is in the scenario's block of firing positions (`+0x16c`, `0x38` bytes a set, the count at
/// `+0x28` and the positions at `+0x2c`).
pub fn firing_position_ref_get_definition(cx: &mut AiCx, key: u32) -> u32 {
    if key == NONE {
        return 0;
    }
    let index = i32::from(key as u16 as i16);
    if key >> 16 & 0x8000 != 0 {
        if sets::dynamic_firing_position_ref_get_definition(cx, key).is_none() {
            return 0;
        }
        let header = cx.mem_u32(FIRING_SETS);
        let data = cx.mem_u32(header.wrapping_add(0x44));
        let size = cx.mem_u32(header.wrapping_add(0x24));
        let set = data.wrapping_add(size.wrapping_mul((key >> 16) & 0x7fff));
        return set.wrapping_add(SET_POSITIONS).wrapping_add(index as u32 * POSITION_BYTES);
    }
    let scenario = cx.mem_u32(SCENARIO);
    let sets_at = cx.mem_u32(scenario.wrapping_add(0x16c));
    let set = sets_at.wrapping_add((key >> 16 & 0xffff).wrapping_mul(0x38));
    if index < 0 || index >= cx.mem_u32(set.wrapping_add(0x28)) as i32 {
        return 0;
    }
    let positions = cx.mem_u32(set.wrapping_add(0x2c));
    positions.wrapping_add(index as u32 * POSITION_BYTES)
}

/// The scenario point (four words) at the start of a position's record.
fn point_of(cx: &mut AiCx, record: u32) -> [u32; 4] {
    gwords::<4>(cx, record)
}

/// `262a90` (stack 0 a position key, stack 1 a pointer to three floats written, stack 2 a pointer to three floats
/// written; `ret 0xc`): the position's place in the world (`210850` of its point) is written at the first
/// pointer; `29d6c0` writes the position's facing at the second, whose third float is then zeroed and which is
/// normalised; whether that has a length. False for a key with no position or no facing.
pub async fn firing_position_get_perch_entry(cx: &mut AiCx<'_>, position: u32, place: u32, direction: u32) -> bool {
    let record = firing_position_ref_get_definition(cx, position);
    if record == 0 {
        return false;
    }
    let point = point_of(cx, record);
    let world = x::game::ai_point_get_position(cx, point).await;
    wvec(cx, place, world);
    let current = [gf(cx, direction), gf(cx, direction.wrapping_add(4)), gf(cx, direction.wrapping_add(8))];
    let (ok, mut facing) = x::ai::firing_position_get_normal(cx, position, current).await;
    wvec(cx, direction, facing);
    if !ok {
        return false;
    }
    facing[2] = 0.0;
    let length = fp::normalise3(&mut facing);
    wvec(cx, direction, facing);
    length > 0.0
}

/// `262af0` (stack 0 a position key, stack 1 a pointer to three floats written, `edi` a pointer to three floats
/// written or none; `ret 8`): the position's place in the world (`210850` of its point) is written at the first
/// pointer and the up vector (`[[0x4687b0]]`) at the register's, when it has one. False for a key with no position.
pub async fn firing_position_get_landing_point(cx: &mut AiCx<'_>, position: u32, place: u32, up: u32) -> bool {
    let record = firing_position_ref_get_definition(cx, position);
    if record == 0 {
        return false;
    }
    let point = point_of(cx, record);
    let world = x::game::ai_point_get_position(cx, point).await;
    wvec(cx, place, world);
    if up != 0 {
        wvec(cx, up, fp::UP);
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Levels and timers
// ---------------------------------------------------------------------------------------------

impl PerceptionLevels for &Actor {
    type Error = std::convert::Infallible;

    fn awareness(&mut self) -> Result<i16, Self::Error> {
        Ok(self.level2())
    }

    fn update_level(&mut self) -> Result<i16, Self::Error> {
        Ok(Actor::update_level(self))
    }
}

/// `263d30` (`eax` an actor): 2 when the actor's word `+0x86` is 3 or more, else 1 when its word `+0x84` is 4 or
/// more, else 0 (`perception_knowledge`).
pub fn actor_get_perception_knowledge(cx: &AiCx, actor: Handle) -> i16 {
    perception_knowledge(&mut cx.actor(actor)).unwrap() as i16
}

/// `2631f0` (stack 0 and 1 two entries of `263210`'s list, eight bytes each with the level at `+4`): `qsort`'s
/// compare, here the levels, signed: 1 when the first is below the second, else -1 (never 0), so the list is
/// ordered with the highest level first.
pub fn perception_qsort_compare_tracks(a: i16, b: i16) -> i32 {
    if a < b { 1 } else { -1 }
}

/// `263670` (`esi` a prop reference): the reference's timers run a tick. Its countdown `+0x1e`, when above zero,
/// loses one and sets `+0x1c` to none as it reaches zero. The observation's word `+0x5c` counts up while its byte
/// `+0x5e` is set, else it is cleared. A reference with a track runs the track block's `+0x28` up (to 0xffff, once
/// its seconds reach 1.5 it clears `+0x2a` and becomes `0xffff`), its `+0xa0` down while above zero, and its `+8`
/// up to `0x7fff` while the reference's byte `+0x27` is 1 or more, else clears it.
pub fn update_prop_timers(cx: &mut AiCx, reference: u32) {
    let (countdown, o27, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (rd16(&r.bytes, 0x1e) as i16, r.o27() as i8, r.track())
    };
    if countdown > 0 {
        let left = (countdown as u16).wrapping_sub(1);
        let r = l2::prop_ref_mut(cx.ai, reference);
        wr16(&mut r.bytes, 0x1e, left);
        if left == 0 {
            r.set_o1c(-1);
        }
    }
    let obs = perception::f25d690(cx, reference);
    {
        let b = obs.bytes_mut(cx.ai);
        if b[0x5e] != 0 {
            let n = rd16(b, 0x5c).wrapping_add(1);
            wr16(b, 0x5c, n);
        } else {
            wr16(b, 0x5c, 0);
        }
    }
    if track == NONE {
        return;
    }
    let dt = cx.tick.dt;
    let b = l2::tb(cx, track);
    let w28 = rd16(b, 0x28);
    if w28 != 0xffff {
        let n = w28.wrapping_add(1);
        wr16(b, 0x28, n);
        if !(f32::from(n as i16) * dt < SLOW_LIMIT) {
            b[0x2a] = 0;
            wr16(b, 0x28, 0xffff);
        }
    }
    let a0 = rd16(b, 0xa0);
    if (a0 as i16) > 0 {
        wr16(b, 0xa0, a0 - 1);
    }
    if o27 >= 1 {
        let w8 = rd16(b, 8);
        if (w8 as i16) < 0x7fff {
            wr16(b, 8, w8.wrapping_add(1));
        }
    } else {
        wr16(b, 8, 0);
    }
}

// ---------------------------------------------------------------------------------------------
// The angle helpers and the look
// ---------------------------------------------------------------------------------------------

/// `263d70` (`eax` an actor, `xmm3` an angle, `xmm5` a float `a`, `xmm0` a float `scale`, stack 0 and 1 two pointers
/// written; `ret 8`): the actor's perception block (`1e51a0`) turns an angle into two rates `(first, second)`,
/// written at the stack's second and first pointers (`263740`'s `[edi]` and `[ebx]`). With no block, or an angle
/// above the block's `+0x10`, both are zero. With `x5 = a * scale`, `x4 = block[+0x14] * scale`, `x7 = x5 * 0.7` and
/// `x6 = x4 * 0.7` cut at 3.5: past the block's `+0xc` the rates are `x4` and `x6`; below its `+8` the first is
/// `x5`, between `+8` and `+0xc` it blends `x5` into `x4` and the second is `x7` until the angle passes 0.8 of
/// `+8`, from where it blends `x7` into `x6` up to `+0xc`.
pub fn actor_get_vision_distances(cx: &mut AiCx, actor: Handle, angle: f32, a: f32, scale: f32) -> (f32, f32) {
    let Some(block) = actor_tail::actor_perception_properties_get(cx, actor) else {
        return (0.0, 0.0);
    };
    let (f08, f0c, f10, f14) = (rdf(&block, 8), rdf(&block, 0xc), rdf(&block, 0x10), rdf(&block, 0x14));
    if angle > f10 {
        return (0.0, 0.0);
    }
    let x5 = a * scale;
    let x4 = f14 * scale;
    let x7 = x5 * SEVEN_TENTHS;
    let mut x6 = x4 * SEVEN_TENTHS;
    if x6 > RATE_CAP {
        x6 = RATE_CAP;
    }
    if angle > f0c {
        return (x4, x6);
    }
    let m = f08 * EIGHT_TENTHS;
    let first = if f08 > angle {
        x5
    } else {
        let span = f0c - f08;
        if 0.0 < span {
            let t = (angle - f08) / span;
            (ONE - t) * x5 + t * x4
        } else {
            x4
        }
    };
    if m > angle {
        return (first, x7);
    }
    let span = f0c - m;
    if 0.0 >= span {
        return (first, x6);
    }
    let t = (angle - m) / span;
    (first, (ONE - t) * x7 + t * x6)
}

/// `263740` (stack 0 an actor, stack 1 a vector `n`, stack 2 a vector `u`, `edx` a vector `v`, `ecx` a vector `w`,
/// stack 3 a float `a`, stack 4 a float `scale`, `edi` and `ebx` pointers written; `ret 0x14`): the three vectors'
/// components along `n`, summed `y`, `z`, `x` on the x87 (the first two stored as floats): an angle `atan2(w . n,
/// sqrt((v . n)^2 + (u . n)^2))` that must be between -pi/4 and pi/6, and the angle's `atan2(v . n, u . n)`
/// absolute, which `263d70` turns into two rates: `(first, second)` for `[edi]` and `[ebx]`. Outside the bounds both
/// are zero.
#[allow(clippy::too_many_arguments)]
pub fn actor_visibility_test_frustum(
    cx: &mut AiCx,
    actor: Handle,
    n: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    w: [f32; 3],
    a: f32,
    scale: f32,
) -> (f32, f32) {
    let x = fp::x87();
    let dot = |p: [f32; 3]| {
        let yz = x.add(x.mul(fp::ld(&x, p[1]), fp::ld(&x, n[1])), x.mul(fp::ld(&x, p[2]), fp::ld(&x, n[2])));
        x.add(yz, x.mul(fp::ld(&x, p[0]), fp::ld(&x, n[0])))
    };
    let s0 = f32::from_bits(x.store32(dot(u)));
    let s1 = f32::from_bits(x.store32(dot(v)));
    let s2 = dot(w);
    let root = x.sqrt(x.add(x.mul(fp::ld(&x, s1), fp::ld(&x, s1)), x.mul(fp::ld(&x, s0), fp::ld(&x, s0))));
    let theta = f32::from_bits(x.store32(x.patan(s2, root)));
    if fp::above(&x, fp::ld(&x, theta), fp::ld(&x, ANGLE_MAX)) || ANGLE_MIN > theta {
        return (0.0, 0.0);
    }
    let angle = f32::from_bits(x.store32(x.abs(x.patan(fp::ld(&x, s1), fp::ld(&x, s0)))));
    actor_get_vision_distances(cx, actor, angle, a, scale)
}

/// `263810` (`eax` the view of `14` words, `ecx` a point of three floats, stack 0 an actor, stack 1 a pointer to a
/// vector (the view's `+0xc`) or none, stack 2 a selector byte, stack 3 a mode word, stack 4 a flag byte, stack 5
/// a pointer to a byte or none; `ret 0x18`): whether the actor looks at the point: 0 (not at all), 1 (far), 2 or 3
/// (near; only for mode 0). The mode must be 0 or 1, else 0; an actor with no perception block (`1e51a0`) sees
/// nothing. The offset from the point to the view's eye is shortened where the line from the eye to the vector
/// crosses the actor's plane (`+0x2c0`, `26d370`). Its squared length must be inside the block's reach (`+4`)
/// scaled by 1 (0.3 or 0.7 for selectors 0 and 1, when the block's flags have bit 0 clear); when it is not the
/// byte, when given, is set. An actor with no unit (`+7`) set and the flag work the far reach through the
/// seats of its target's unit (`c8b80`, `c8f60`, walked in Rust: [`crate::seats`]): each occupant's cross vectors give two more rates by `263740`,
/// the greater of each kept; else the far reach is the scaled reach and the near 0.7 of that.
#[allow(clippy::too_many_arguments)]
pub async fn actor_visibility_at_point(
    cx: &mut AiCx<'_>,
    actor: Handle,
    point: [f32; 3],
    eye: &Eye,
    view_at: Option<[f32; 3]>,
    selector: i8,
    mode: u16,
    flag: bool,
    seen: u32,
) -> u16 {
    if mode > 1 {
        return 0;
    }
    let Some(block) = actor_tail::actor_perception_properties_get(cx, actor) else {
        return 0;
    };
    let reach = rdf(&block, 4);
    let e = [eye[0], eye[1], eye[2]].map(f32::from_bits);
    let mut d = [e[0] - point[0], e[1] - point[1], e[2] - point[2]];
    let (o7, qa, qb, qc) = {
        let a = cx.actor(actor);
        (a.o7(), rd_vec(&a.bytes, 0x2a8), rd_vec(&a.bytes, 0x2b4), rd_vec(&a.bytes, 0x2c0))
    };
    let plane_normal = qc;
    if let Some(at) = view_at.filter(|_| o7 == 0) {
        let dy = at[1] - e[1];
        let dz = at[2] - e[2];
        let dx = at[0] - e[0];
        let length = dz * dz + dy * dy + dx * dx;
        if length > OFFSET_MIN {
            let along = point[1] * plane_normal[1] + point[2] * plane_normal[2] + plane_normal[0] * point[0];
            let plane = [plane_normal[0], plane_normal[1], plane_normal[2], along];
            if let Some(t) = eval::vector_plane_intersection(plane, [dx, dy, dz], e) {
                let t = if 0.0 > t {
                    None
                } else if t > ONE {
                    Some(ONE)
                } else if t > 0.0 {
                    Some(t)
                } else {
                    None
                };
                if let Some(t) = t {
                    d = [dx * t + e[0] - point[0], dy * t + e[1] - point[1], dz * t + e[2] - point[2]];
                }
            }
        }
    }
    let squared = d[2] * d[2] + d[1] * d[1] + d[0] * d[0];
    let note = |cx: &mut AiCx| {
        if seen != 0 {
            cx.mem_write(seen, &[1]);
        }
    };
    if !(reach * reach > squared) {
        note(cx);
        return 0;
    }
    let mut scale = ONE;
    if rd8(&block, 0) & 1 == 0 {
        match selector {
            0 => scale = THREE_TENTHS,
            1 => scale = SEVEN_TENTHS,
            _ => {}
        }
    }
    let scaled = scale * reach;
    if !(scaled * scaled > squared) {
        note(cx);
        return 0;
    }
    let (far, near);
    if o7 != 0 || !flag {
        far = scaled;
        near = scaled * SEVEN_TENTHS;
    } else {
        // `263740`'s first answer is `[edi]` (the far rate), its second `[ebx]` (the near).
        let (mut a, mut b) = actor_visibility_test_frustum(cx, actor, d, qa, qb, qc, reach, scale);
        let target = cx.actor(actor).o26c();
        if target != NONE {
            for seat in seats::unit_seats(cx, target) {
                let occupant = seats::seat_occupant(cx, seat.unit, seat.seat);
                if occupant == NONE || l2::body_u32(cx, occupant, 0x13c) == NONE {
                    continue;
                }
                let f = [l2::body_f32(cx, occupant, 0x18c), l2::body_f32(cx, occupant, 0x190), l2::body_f32(cx, occupant, 0x194)];
                let up = fp::UP;
                let mut c = [up[1] * f[2] - up[2] * f[1], up[2] * f[0] - up[0] * f[2], f[1] * up[0] - up[1] * f[0]];
                fp::normalise3(&mut c);
                let cross = [c[2] * f[1] - c[1] * f[2], c[0] * f[2] - f[0] * c[2], f[0] * c[1] - c[0] * f[1]];
                let (first, second) = actor_visibility_test_frustum(cx, actor, d, f, c, cross, reach, scale);
                if second > b {
                    b = second;
                }
                if first > a {
                    a = first;
                }
            }
        }
        far = a;
        near = b;
    }
    if mode == 0 && near * near > squared {
        return if NEAR_SQUARED > squared { 3 } else { 2 };
    }
    u16::from(far * far > squared)
}

// ---------------------------------------------------------------------------------------------
// The eight slots
// ---------------------------------------------------------------------------------------------

/// Whether the prop reference handle names a live reference (the index under the high water mark, the salt the
/// handle's).
fn ref_live(cx: &AiCx, raw: u32) -> bool {
    match cx.ai.prop_refs.handle_at(raw as u16) {
        Some(h) => (h.raw() >> 16) as u16 == (raw >> 16) as u16,
        None => false,
    }
}

fn set_slot(cx: &mut AiCx, actor: Handle, index: usize, value: u32) {
    let mut slots = cx.actor(actor).slots_5c();
    slots[index] = value;
    cx.actor_mut(actor).set_slots_5c(slots);
}

/// A new track (`16b840` of `[0x502414]`): its handle, none when the array is full.
fn make_track(cx: &mut AiCx) -> u32 {
    cx.ai.tracks.alloc(Track::default()).map_or(NONE, |h| h.raw())
}

/// `263210` (stack 0 an actor; `ret 4`): the actor chooses which eight prop references keep their tracks. A slot
/// (`+0x5c`, eight) that holds a live reference with a track marks its object (stamp `[0x4de2fc]`); the
/// reference's `+0x1a` takes its prop's `+0xc`; it is listed with that level when the level is above zero and its
/// kind's row word `+8` is 2, else its track is let go (`25c780`). Any other slot is cleared. The actor's chain of
/// references (`+0x58`) adds each at state 1 or more whose object is not yet marked, the same way, to at most
/// fifty. A list over eight is sorted by level, highest first (`qsort` with `2631f0`). The list is then walked in
/// order into the slots until they hold eight: a reference with no track is given one (`16b840`; when none is free
/// the stale ones are released once, `25db60`, and it is tried again), the actor's view (`2640c0`, `2641c0`)
/// is taken and `264330` runs on it; one that has a track is kept; a reference that gets no slot lets go of its
/// track, state and rate. Slots not filled are cleared.
pub async fn actor_acknowledged_props_update(cx: &mut AiCx<'_>, actor: Handle) {
    let mut chain = cx.actor(actor).prop_refs();
    let stamp = begin_marks(cx);
    let mut list: Vec<(u32, i16)> = Vec::new();
    for i in 0..8usize {
        let slot = cx.actor(actor).slots_5c()[i];
        if slot == NONE {
            continue;
        }
        if !ref_live(cx, slot) || l2::prop_ref(cx.ai, slot).track() == NONE {
            set_slot(cx, actor, i, NONE);
            continue;
        }
        let (object, prop, kind) = {
            let r = l2::prop_ref(cx.ai, slot);
            (r.object(), r.prop(), r.o18())
        };
        mark(cx, object, stamp);
        let level = l2::prop(cx.ai, prop).oc();
        l2::prop_ref_mut(cx.ai, slot).set_o1a(level);
        if level > 0 && l2::kind_row(kind, 0x263210).1 == 2 {
            list.push((slot, level));
        } else {
            perception::prop_remove_tracking(cx, actor, slot);
        }
    }
    while chain != NONE {
        let reference = chain;
        let (state, next, object, prop, kind) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.o24(), r.next(), r.object(), r.prop(), r.o18())
        };
        chain = next;
        if state < 1 || !mark(cx, object, stamp) {
            continue;
        }
        let level = l2::prop(cx.ai, prop).oc();
        l2::prop_ref_mut(cx.ai, reference).set_o1a(level);
        if l2::kind_row(kind, 0x263210).1 != 2 || list.len() as i16 >= 50 {
            continue;
        }
        list.push((reference, level));
    }
    end_marks(cx);
    let count = list.len();
    if count as i16 > 8 {
        crt_qsort(&mut list, &|a, b| perception_qsort_compare_tracks(a.1, b.1));
    }
    let mut kept = 0usize;
    let mut next = 0usize;
    let mut tried = false;
    let mut eye: Eye = [0; 14];
    let mut view: Eye = [0; 14];
    while next < count {
        let reference = list[next].0;
        if l2::prop_ref(cx.ai, reference).track() == NONE {
            let mut made = make_track(cx);
            l2::prop_ref_mut(cx.ai, reference).set_track(made);
            if made == NONE && !tried {
                if perception::tracking_data_cleanup(cx) {
                    made = make_track(cx);
                    l2::prop_ref_mut(cx.ai, reference).set_track(made);
                }
                tried = true;
            }
            if made != NONE {
                perception::init_new_track(l2::track_mut(cx.ai, made));
                let object = l2::prop_ref(cx.ai, reference).object();
                perception::actor_perception_find_target_data(cx, object, &mut view).await;
                let point = [view[3], view[4], view[5]].map(f32::from_bits);
                if perception::actor_perception_find_sense_position(cx, actor, point, &mut eye).await {
                    actor_prop_state_refresh(cx, actor, reference, &eye, Some(&view), false).await;
                }
            }
        }
        if l2::prop_ref(cx.ai, reference).track() != NONE {
            set_slot(cx, actor, kept, reference);
            kept += 1;
        }
        next += 1;
        if kept >= 8 {
            break;
        }
    }
    if next >= count && kept < 8 {
        let mut slots = cx.actor(actor).slots_5c();
        slots[kept..].fill(NONE);
        cx.actor_mut(actor).set_slots_5c(slots);
    }
    for &(reference, _) in &list[next.min(count)..] {
        if l2::prop_ref(cx.ai, reference).track() != NONE {
            perception::prop_remove_tracking(cx, actor, reference);
            let r = l2::prop_ref_mut(cx.ai, reference);
            r.set_o24(0);
            r.set_o10(0.0);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The actor's step
// ---------------------------------------------------------------------------------------------

/// The reference gives up: the actor lets go of it (`1e2150`) and its track and state are cleared (`25c820`).
async fn let_go(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    actors::actor_flush_prop(cx, reference, actor).await;
    perception::prop_unacknowledge(cx, reference, actor);
}

/// `262ba0` (`eax` an actor): the actor's step of the target update. An actor with its second notice (`+0x44`) set
/// refreshes its eight slots (`263210`); `265680` runs. Each prop reference of the actor's chain (`+0x58`, the next
/// taken before the reference is handled) runs its timers (`263670`), then its level `+0xc`: an actor that is
/// selected (`+0x48`) and whose level is at least its `+0x50`, once, resets it to 0 and refreshes the reference's
/// view and target score; any other reference adds its kind's rate (`470f12`, the row word `+2`) and 25 when it is
/// the actor's target (`+0x338`). The level is kept as the best (from 1); the target's reference is at level 3 and
/// refreshes. By the reference's state it then moves on: 0 begins (`25c230`) a reference at state 1 whose kind
/// does not keep it, else counts up its `+0x10` by the actor's rate (`2683f0`) and, over 1, begins it and, with
/// byte `+0x27` set, notes it lost (`25c860`); 1 with its byte `+0x27` clear that counts becomes 2 and starts a
/// grace countdown in its track (0.33 s), or lets go; 2 holds or becomes lost (`25c860`) when the target left the
/// place seen (`b9dd0`, more than a unit); 3 with a block at state 3 times out its block's `+0x8e` or lets go;
/// 4 counts like 0 and drops a level. A state that changed re-scores the reference (`265d30`, into its track
/// block `+0x3c`); a reference of an actor that looked (`264330`); a reference whose observation's `+0x68` is
/// set at state 1 or more is noted (`25ac00`). The actor ends with the best level (`+0x50`), the target's track
/// block at state 5 (`+0x34c`) and 6 (`+0x350` counts up, none stays) read.
pub async fn actor_perception_update(cx: &mut AiCx<'_>, actor: Handle) {
    if cx.actor(actor).notice_b() != 0 {
        actor_acknowledged_props_update(cx, actor).await;
    }
    x::ai::actor_perception_refresh_danger_zone(cx, actor).await;
    let mut best: i16 = 1;
    let mut once = false;
    let mut eye: Eye = [0; 14];
    let mut view: Eye = [0; 14];
    let mut current = cx.actor(actor).prop_refs();
    while current != NONE {
        let reference = current;
        let (next, state_before) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.next(), r.o24())
        };
        let mut seen = false;
        let mut observed = false;
        update_prop_timers(cx, reference);
        let (target, selected, floor) = {
            let a = cx.actor(actor);
            (a.o338(), a.selected(), a.o50())
        };
        let level = l2::prop_ref(cx.ai, reference).o0c();
        if !once && level >= floor && selected != 0 {
            seen = true;
            observed = true;
            l2::prop_ref_mut(cx.ai, reference).set_o0c(0);
            once = true;
        } else {
            let r = l2::prop_ref_mut(cx.ai, reference);
            let mut level = level.wrapping_add(kind_row2(r.o18(), 0x262ba0));
            if reference == target {
                level = level.wrapping_add(0x19);
            }
            r.set_o0c(level);
        }
        let level = l2::prop_ref(cx.ai, reference).o0c();
        if level > best {
            best = level;
        }
        if reference == target {
            l2::prop_ref_mut(cx.ai, reference).set_o1a(3);
            seen = true;
        }
        if seen {
            let object = l2::prop_ref(cx.ai, reference).object();
            perception::actor_perception_find_target_data(cx, object, &mut view).await;
            let point = [view[3], view[4], view[5]].map(f32::from_bits);
            if !perception::actor_perception_find_sense_position(cx, actor, point, &mut eye).await {
                seen = false;
            } else if observed && perception::prop_should_refresh_status(cx, reference) {
                x::ai::prop_status_refresh(cx, actor, reference, &eye, &view).await;
            }
        }
        step(cx, actor, reference, target).await;
        // The state changed: the reference is scored again.
        let (state, track) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.o24(), r.track())
        };
        if state != state_before && track != NONE {
            let score = x::ai::actor_compute_prop_target_weight(cx, actor, Handle::from_raw(reference)).await;
            wrf(l2::tb(cx, track), 0x3c, score);
        }
        if seen {
            actor_prop_state_refresh(cx, actor, reference, &eye, Some(&view), false).await;
        }
        let noted = rd8(perception::f25d690(cx, reference).bytes(cx.ai), 0x68) != 0;
        if noted && l2::prop_ref(cx.ai, reference).o24() >= 1 {
            perception::stimuli_refresh(cx, reference, actor).await;
        }
        current = next;
    }
    let target = cx.actor(actor).o338();
    if target != NONE {
        if let Some(t) = perception::prop_view_get(cx, target) {
            if rd16(l2::tb(cx, t), 0) as i16 >= 5 {
                cx.actor_mut(actor).set_o34c(1);
            }
        }
        if let Some(t) = perception::prop_view_get(cx, target) {
            if rd16(l2::tb(cx, t), 0) as i16 >= 6 {
                let a = cx.actor_mut(actor);
                a.set_o350(0);
                a.set_o50(best);
                return;
            }
        }
    }
    let a = cx.actor_mut(actor);
    let counter = a.o350();
    if counter != NONE {
        a.set_o350(counter.wrapping_add(1));
    }
    a.set_o50(best);
}

/// `262ba0`'s switch on the reference's state (a jump table at `0x2631dc`; any state past 4 does nothing).
async fn step(cx: &mut AiCx<'_>, actor: Handle, reference: u32, target: u32) {
    let (state, prop, kind, o26, o27, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.o24(), r.prop(), r.o18(), r.o26() as i8, r.o27(), r.track())
    };
    match state {
        0 => {
            if l2::prop(cx.ai, prop).o4() == 1 && l2::kind_row(kind, 0x262ba0).0 == 0 {
                perception::prop_acknowledge(cx, actor, reference, 0).await;
                l2::prop_ref_mut(cx.ai, reference).set_o10(ONE);
            } else if o26 <= 0 {
                l2::prop_ref_mut(cx.ai, reference).set_o10(0.0);
            } else if tick_rate(cx, actor, reference, o26).await {
                perception::prop_acknowledge(cx, actor, reference, 0).await;
                if (o27 as i8) < 1 && perception::allow_orphanhood(cx, reference) {
                    perception::prop_orphan(cx, reference).await;
                }
                l2::prop_ref_mut(cx.ai, reference).set_o10(ONE);
            }
        }
        4 => {
            if o27 == 0 {
                perception::prop_orphan(cx, reference).await;
                l2::prop_ref_mut(cx.ai, reference).set_o10(0.0);
            } else if tick_rate(cx, actor, reference, o26).await {
                perception::prop_acknowledge(cx, actor, reference, -1).await;
            }
        }
        2 => {
            if !perception::allow_orphanhood(cx, reference) {
                let_go(cx, reference, actor).await;
            } else if o27 as i8 > 0 {
                perception::prop_acknowledge(cx, actor, reference, -1).await;
            } else {
                let object = l2::prop_ref(cx.ai, reference).object();
                let here = x::obj::object_get_origin(cx, object).await;
                let lost = match (track != NONE).then(|| rd16(l2::tb(cx, track), 0xa0)).filter(|&w| w != 0) {
                    Some(_) => {
                        let obs = perception::f25d690(cx, reference);
                        let b = obs.bytes(cx.ai);
                        let dy = rdf(b, 8) - here[1];
                        let dx = rdf(b, 4) - here[0];
                        dy * dy + dx * dx > ONE
                    }
                    None => true,
                };
                if lost {
                    perception::prop_orphan(cx, reference).await;
                }
            }
        }
        1 => {
            if o27 == 0 && perception::prop_should_refresh_status(cx, reference) {
                if perception::allow_orphanhood(cx, reference) {
                    let block = perception::f25d740(cx, reference);
                    l2::prop_ref_mut(cx.ai, reference).set_o24(2);
                    if let Some(t) = block {
                        let ticks = l2::ticks(cx, GRACE);
                        wr16(l2::tb(cx, t), 0xa0, ticks as u16);
                    }
                } else {
                    perception::prop_unacknowledge(cx, reference, actor);
                }
            }
        }
        3 => {
            if !perception::allow_orphanhood(cx, reference) {
                let_go(cx, reference, actor).await;
                return;
            }
            let block = perception::prop_view_get(cx, reference);
            if let Some(t) = block {
                if l2::tb(cx, t)[0x88] == 0 {
                    let mut limit = SLOW_LIMIT;
                    if x::ai::actor_weapon_properties_get(cx, actor).is_some_and(|weapon| weapon.f1c > 0.0) {
                        limit = FAST_LIMIT;
                    }
                    let dt = cx.tick.dt;
                    let b = l2::tb(cx, t);
                    if rd16(b, 0x8a) as i16 >= 2 {
                        let n = rd16(b, 0x90).wrapping_add(1);
                        wr16(b, 0x90, n);
                        if !(f32::from(n as i16) * dt < limit) {
                            b[0x88] = 1;
                        }
                    } else {
                        wr16(b, 0x90, 0);
                    }
                }
            }
            if o27 as i8 > 0 {
                let r = l2::prop_ref_mut(cx.ai, reference);
                r.set_o24(4);
                r.set_o10(0.0);
            } else if let Some(t) = block {
                let flagged = g8_block(cx, t, 0x69) != 0;
                let loss: u16 = match (reference == target, flagged) {
                    (true, true) => 2,
                    (true, false) => 0,
                    (false, true) => 3,
                    (false, false) => 1,
                };
                let b = l2::tb(cx, t);
                let left = rd16(b, 0x8e).wrapping_sub(loss);
                wr16(b, 0x8e, left);
                if (left as i16) < 0 {
                    let_go(cx, reference, actor).await;
                }
            }
        }
        _ => {}
    }
}

fn g8_block(cx: &mut AiCx, track: u32, at: usize) -> u8 {
    l2::tb(cx, track)[at]
}

/// The rate step shared by states 0 and 4: the reference's `+0x10` takes what the actor lets the reference's
/// observation pass this tick (`2683f0`); whether it reached 1.
async fn tick_rate(cx: &mut AiCx<'_>, actor: Handle, reference: u32, mode: i8) -> bool {
    let rate = x::ai::get_awareness_delta(cx, reference, actor, i16::from(mode)).await;
    let r = l2::prop_ref_mut(cx.ai, reference);
    let total = r.o10() + rate;
    r.set_o10(total);
    !(total < ONE)
}

/// `264210` (`esi` a prop reference, `edi` an actor): the reference's track is refreshed: the actor's view of the
/// observation's point (`2641c0`, `+4` of the block `25d690` finds), and where it has one `264330` runs on it with
/// no second view and the flag set.
pub async fn force_prop_position_refresh(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    let obs = perception::f25d690(cx, reference);
    let point = {
        let b = obs.bytes(cx.ai);
        [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
    };
    let mut eye: Eye = [0; 14];
    if perception::actor_perception_find_sense_position(cx, actor, point, &mut eye).await {
        actor_prop_state_refresh(cx, actor, reference, &eye, None, true).await;
    }
}

#[cfg(test)]
mod tests;
