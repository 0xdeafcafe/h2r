//! Firing position sets (lane 15): `26d9c0` to `26e370`, less the two of `firing_positions` (`26dbd0`,
//! `26def0`) and the evaluation lane's (`26d290`, `26d570`, in [`super::eval`]).
//!
//! A firing set is a slot of `Ai::firing_sets` (`[0x51eca4]`, `0x484` bytes): the word `+2` is its kind, the
//! dword `+4` the object it is for, the word `+8` how many positions it holds, the word `+0xa` how many actors hold
//! it, a scenario point at `+0xc`, two unit vectors `+0x1c` and `+0x28`, a cached answer (byte `+0x38`, good
//! until the tick in `+0x3c`), a mask of the positions that exist (`+0x40`), the positions (`0x20` bytes each from
//! `+0x44`) and one word of use for each (from `+0x444`). A position's reference is a dword: its index in the
//! low word and its set's slot in the high word, which is what an actor keeps at `+0x3f8`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::l2::{self, rd8, rd16, rd32, rdf, wr8, wr16, wr32, wrf};
use crate::x;

const NONE: u32 = u32::MAX;

/// Where the positions start in a set, and how many bytes one takes.
const POSITIONS: usize = 0x44;
const POSITION: usize = 0x20;
/// The mask of the positions that exist (one word: a set holds at most 32).
const MASK: usize = 0x40;
/// The words of use, one for each position.
const USE: usize = 0x444;

/// `[0x4687b0]` times `[0x45dc1c]`: how far above its place a position's point is lifted (`0.05`).
const LIFT: f32 = f32::from_bits(0x3d4c_cccd);
/// `[0x45dc68]`: `0.1`, the speed an object keeps under to be stood still.
const STILL: f32 = f32::from_bits(0x3dcc_cccd);
/// `[0x45dbf8]`: `15.0`, how near the actor is to an object that holds a position.
const NEAR: f32 = 15.0;
/// `[0x45dc84]`: `0.9`, the least dot of the set's up vector with the object's.
const UP_DOT: f32 = f32::from_bits(0x3f66_6666);
/// `[0x45e0dc]`: `0.99`, the least dot of the set's forward vector with the object's.
const FORWARD_DOT: f32 = f32::from_bits(0x3f7d_70a4);
/// `[0x45e178]`: `0.0025` and `[0x45e468]`: `0.04`, the squared distance a set of kind 1 (and of another kind) allows
/// between the object's place and the set's.
const KIND_1_REACH: f32 = f32::from_bits(0x3b23_d70b);
const OTHER_REACH: f32 = f32::from_bits(0x3d23_d70b);
/// `[0x45dbf0]`: `5.0`, the seconds an actor goes without a set before it lets go of its position.
const GIVE_UP_SECONDS: f32 = 5.0;
/// `[0x4407b8]`: `0.15`, how far along the view's up vector `26e180` moves the point.
const NUDGE: f32 = f32::from_bits(0x3e19_999a);
/// `[0x45dc20]`: `0.25`, the share of the view's heading `26e180` steps back or on.
const STEP: f32 = 0.25;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26d9c0, "firing_positions::sets::dynamic_firing_point_initialize"),
    (0x26db50, "firing_positions::sets::dynamic_firing_set_find"),
    (0x26dc20, "firing_positions::sets::dynamic_firing_set_discard"),
    (0x26dc90, "firing_positions::sets::firing_set_update"),
    (0x26dde0, "firing_positions::sets::actor_dynamic_firing_positions_update"),
    (0x26df40, "firing_positions::sets::support_object_accessible"),
    (0x26e030, "firing_positions::sets::dynamic_firing_position_ref_get_definition"),
    (0x26e090, "firing_positions::sets::object_get_dynamic_cover_points"),
    (0x26e180, "firing_positions::sets::dynamic_firing_position_find_test_point"),
    (0x26e370, "firing_positions::sets::dynamic_firing_set_handle_deleted_object"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `26d9c0` (`eax` a set, `cx` a position index, `edx` a pointer to a scenario point of four words; stack 0 a word of
/// use, stack 1 a dword the position keeps at `+0x14`, stack 2 a pointer to a direction of three floats or none):
/// the set takes a position at the index. Nothing is taken when the index is not in `0..32` or the set has the
/// position already (both answer as the index says: false, true). The point is lifted by `up * 0.05`, put in the
/// structure bsp (`14a280`) and its cluster word (the leaf's first word) kept at `+0x12`, even when it is none, which
/// refuses the position. A direction becomes the position's two angles (`11df30`, at `+0x18`), none zeroes them.
/// The word of use `1` to `3` marks the position `0x90` as well as `0x40`.
pub async fn dynamic_firing_point_initialize(cx: &mut AiCx<'_>, set: u32, index: i16, point: u32, word: i16, value: u32, direction: u32) -> bool {
    if !(0..0x20).contains(&index) {
        return false;
    }
    let i = index as usize;
    if rd32(&l2::firing_set(cx.ai, set).bytes, MASK) & (1 << i) != 0 {
        return true;
    }
    let mut raw = [0u8; 16];
    cx.mem_read(point, &mut raw);
    let words: [u32; 4] = std::array::from_fn(|k| rd32(&raw, 4 * k));
    let mut place = x::game::ai_point_get_position(cx, words).await;
    for (p, up) in place.iter_mut().zip(fp::UP) {
        *p += up * LIFT;
    }
    let leaf = x::coll::bsp3d_test_point(cx, place).await;
    if leaf == NONE {
        return false;
    }
    let cluster = x::coll::bsp_leaf_cluster(cx, leaf);
    let at = POSITIONS + i * POSITION;
    wr16(&mut l2::firing_set_mut(cx.ai, set).bytes, at + 0x12, cluster);
    if cluster == 0xffff {
        return false;
    }
    let angles = if direction != 0 {
        let mut d = [0u8; 12];
        cx.mem_read(direction, &mut d);
        Some(x::math::euler_angles2d_from_vector3d(cx, std::array::from_fn(|k| rdf(&d, 4 * k))).await)
    } else {
        None
    };
    let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
    let mask = rd32(b, MASK) | 1 << i;
    wr32(b, MASK, mask);
    wr32(b, at + 0x14, value);
    b[at..at + 16].copy_from_slice(&raw);
    wr16(b, at + 0xe, 0);
    wr16(b, at + 0x10, 0xffff);
    let [a, e] = angles.unwrap_or([0.0, 0.0]);
    wrf(b, at + 0x18, a);
    wrf(b, at + 0x1c, e);
    let mut flags = rd16(b, at + 0xe) | 0x40;
    if word > 0 && word <= 3 {
        flags |= 0x90;
    }
    wr16(b, at + 0xe, flags);
    wr16(b, USE + 2 * i, word as u16);
    true
}

/// `26db50` (stack 0 an object, stack 1 a word): the first firing set, in slot order, made for the object with the
/// kind in its word `+2`; none when there is none.
pub fn dynamic_firing_set_find(cx: &AiCx<'_>, object: u32, kind: i16) -> u32 {
    for (h, set) in cx.ai.firing_sets.iter() {
        if rd32(&set.bytes, 4) == object && rd16(&set.bytes, 2) == kind as u16 {
            return h.raw();
        }
    }
    NONE
}

/// `26dc20` (`eax` an actor): the actor lets go of its firing set (`+0x3f4`): the set it held is taken from the
/// actor after `1e22d0` (with the flag set) has reset it, and the set loses a holder; the last holder to go frees the
/// set (`16ba40`). Retail does not look at the actor's word: a none set stops by name where retail reads slot `0xffff`.
pub async fn dynamic_firing_set_discard(cx: &mut AiCx<'_>, actor: Handle) {
    let set = cx.actor(actor).o3f4();
    crate::actors::actor_flush_position_indices(cx, true, actor).await;
    cx.actor_mut(actor).set_o3f4(NONE);
    let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
    let holders = rd16(b, 0xa).wrapping_sub(1);
    wr16(b, 0xa, holders);
    if holders == 0 {
        let h = l2::handle(&cx.ai.firing_sets, set, "firing set");
        let _ = cx.ai.firing_sets.free(h);
    }
}

/// `26dc90` (`eax` a set): whether the set still stands where its object does, remembered for the tick. The
/// answer of the byte `+0x38` stands while the tick is not past the one in `+0x3c`. Otherwise the byte is cleared
/// and the answer is false for a set with no object or whose object's up (`b9fc0`'s second vector) is under `0.9`
/// along the set's `+0x1c` or, for a set of kind 1, whose forward is under `0.99` along its `+0x28`; then the object's
/// place for a firing position (`26bfa0`, from the forward vector) must be within a squared distance of `0.0025`
/// (kind 1) or `0.04` of the set's point `+0xc` (`210a30`). The tick is kept at `+0x3c` and a true answer at `+0x38`.
pub async fn firing_set_update(cx: &mut AiCx<'_>, set: u32) -> bool {
    let now = cx.tick.tick;
    let (until, cached, object, kind) = {
        let b = &l2::firing_set(cx.ai, set).bytes;
        (rd32(b, 0x3c) as i32, rd8(b, 0x38) != 0, rd32(b, 4), rd16(b, 2))
    };
    if now as i32 <= until {
        return cached;
    }
    wr8(&mut l2::firing_set_mut(cx.ai, set).bytes, 0x38, 0);
    let ok = f26dc90_stands(cx, set, object, kind).await;
    let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
    if ok {
        wr8(b, 0x38, 1);
    }
    wr32(b, 0x3c, now);
    ok
}

/// What `26dc90` decides once its cache has run out.
async fn f26dc90_stands(cx: &mut AiCx<'_>, set: u32, object: u32, kind: u16) -> bool {
    if object == NONE {
        return false;
    }
    let mut forward = [0.0f32; 3];
    let mut up = [0.0f32; 3];
    x::obj::object_get_orientation(cx, object, Some(&mut forward), Some(&mut up)).await;
    let reach = if kind == 1 {
        let b = &l2::firing_set(cx.ai, set).bytes;
        let along_up = (rdf(b, 0x20) * up[1] + rdf(b, 0x24) * up[2]) + rdf(b, 0x1c) * up[0];
        if UP_DOT > along_up {
            return false;
        }
        let along_forward = (rdf(b, 0x2c) * forward[1] + rdf(b, 0x30) * forward[2]) + rdf(b, 0x28) * forward[0];
        if FORWARD_DOT > along_forward {
            return false;
        }
        KIND_1_REACH
    } else {
        OTHER_REACH
    };
    // The point `26bfa0` is asked about is the forward vector and the word the stack held, which retail does not
    // set; the word is not read unless `26bfa0` leaves it, and it leaves the point whole when it finds no place.
    let point = [forward[0].to_bits(), forward[1].to_bits(), forward[2].to_bits(), 0];
    let (word, point) = x::ai::object_get_pathfinding_location(cx, object, point).await;
    if word == NONE {
        return false;
    }
    let home: [u32; 4] = {
        let b = &l2::firing_set(cx.ai, set).bytes;
        std::array::from_fn(|k| rd32(b, 0xc + 4 * k))
    };
    let squared = x::game::ai_distance_squared3d(cx, point, home).await;
    reach >= squared
}

/// `26dde0` (stack 0 an actor): the per-tick upkeep of the actor's firing position (`+0x3f8`, an object). With none,
/// nothing. An actor that has a target (`+0x26c`) lets the position go (`26def0`). Otherwise, if the object is near
/// and still enough (`26df40`, strict when the actor holds no set), the actor's counter (`+0x3fc`) is cleared and the
/// actor keeps its set (`26dc90`), or takes the object's set (`26db50` for kind 0, else the one `26d570` makes:
/// `26dbd0`), which adds `rate << 3` to its word `+0x2c`. When none of that holds the set goes (`26dc20`) and the
/// counter counts a tick; past five seconds the position goes too (`26def0`) and the word `+0x2c` is cleared.
pub async fn actor_dynamic_firing_positions_update(cx: &mut AiCx<'_>, actor: Handle) {
    let (object, target) = {
        let a = cx.actor(actor);
        (a.o3f8(), a.o26c())
    };
    if object == NONE {
        return;
    }
    if target != NONE {
        crate::firing_positions::actor_dynamic_firing_set_support_object(cx, actor, NONE).await;
        return;
    }
    let held = cx.actor(actor).o3f4();
    let mut stands = support_object_accessible(cx, actor, object, held != NONE).await;
    if stands {
        let (held, object) = {
            let a = cx.actor_mut(actor);
            a.set_o3fc(0);
            (a.o3f4(), a.o3f8())
        };
        if held == NONE {
            let mut set = dynamic_firing_set_find(cx, object, 0);
            if set == NONE {
                let object = cx.actor(actor).o3f8();
                set = crate::firing_positions::eval::dynamic_firing_set_new_automatic(cx, object).await;
            }
            if set == NONE {
                stands = false;
            } else {
                crate::firing_positions::dynamic_firing_set_attach(cx, actor, set);
                let step = (cx.tick.rate_hz as u16) << 3;
                let a = cx.actor_mut(actor);
                let word = rd16(&a.bytes, 0x2c).wrapping_add(step);
                wr16(&mut a.bytes, 0x2c, word);
            }
        } else {
            stands = firing_set_update(cx, held).await;
        }
        if stands {
            return;
        }
    }
    if cx.actor(actor).o3f4() != NONE {
        dynamic_firing_set_discard(cx, actor).await;
    }
    let ticks = {
        let a = cx.actor_mut(actor);
        let n = a.o3fc().wrapping_add(1);
        a.set_o3fc(n);
        n as i16
    };
    if f32::from(ticks) * cx.tick.dt > GIVE_UP_SECONDS {
        crate::firing_positions::actor_dynamic_firing_set_support_object(cx, actor, NONE).await;
        wr16(&mut cx.actor_mut(actor).bytes, 0x2c, 0);
    }
}

/// `26df40` (`eax` an actor, `ecx` an object, stack 0 a flag byte): whether the actor is near enough to the object
/// (a squared distance under `15`, summed on the x87 as `dz*dz + dx*dx + dy*dy`) for it to hold a position there. With
/// the flag clear the object's outermost parent (`baf80`) must also be nearly still (its speed under `0.1`). A none
/// object is false. The object's place and speed are at `+0x30` and `+0x88` of its body.
pub async fn support_object_accessible(cx: &mut AiCx<'_>, actor: Handle, object: u32, flag: bool) -> bool {
    if object == NONE {
        return false;
    }
    let root = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(object)).await;
    let x87 = fp::x87();
    if !flag {
        let [vx, vy, vz] = [0x88, 0x8c, 0x90].map(|o| fp::ld(&x87, l2::body_f32(cx, root, o)));
        let speed = fp::length3(&x87, vx, vy, vz);
        if !fp::above(&x87, fp::ld(&x87, STILL), speed) {
            return false;
        }
    }
    let at = cx.actor(actor).o238();
    let [dx, dy, dz] = [0, 1, 2].map(|k| x87.sub(fp::ld(&x87, at[k]), fp::ld(&x87, l2::body_f32(cx, root, 0x30 + 4 * k as u32))));
    let squared = x87.add(x87.add(x87.mul(dz, dz), x87.mul(dx, dx)), x87.mul(dy, dy));
    fp::above(&x87, fp::ld(&x87, NEAR), x87.sqrt(squared))
}

/// `26e030` (stack 0 a position's reference: the index in the low word, the set's slot in the high word, less its
/// top bit): the position's `0x20` bytes, none when the index is negative or not under the set's count (the word
/// `+8`) or its bit is not in the mask.
pub fn dynamic_firing_position_ref_get_definition<'a>(cx: &'a AiCx<'_>, reference: u32) -> Option<&'a [u8]> {
    let index = i32::from(reference as u16 as i16);
    let b = &l2::firing_set(cx.ai, (reference >> 16) & 0x7fff).bytes;
    if index < 0 || index >= i32::from(rd16(b, 8) as i16) {
        return None;
    }
    let word = MASK + (index as usize >> 5) * 4;
    if word + 4 > b.len() || rd32(b, word) & (1 << (index & 31)) == 0 {
        return None;
    }
    let at = POSITIONS + index as usize * POSITION;
    b.get(at..at + POSITION)
}

/// `26e090` (stack 0 an object, stack 1 a pointer to `max` records of `0x70` bytes, written, stack 2 a pointer to
/// `max` words or none, written, stack 3 `max`): the markers of the object (`b8d30`) named `0x6c0`, then `0x6c1`,
/// then `0x6c2`, each into the records after those before and each asked for what is left of `max`. The kind
/// words are 2, 1 and 3 for the markers of each name. The count found is returned in `ax`.
pub async fn object_get_dynamic_cover_points(cx: &mut AiCx<'_>, object: u32, records: u32, kinds: u32, max: i16) -> i16 {
    let mut found = x::obj::fb8d30_into(cx, object, 0x1000_06c0, i32::from(max) as u32, records).await;
    if kinds != 0 && found > 0 {
        cx.mem_write(kinds, &[2, 0].repeat(found as usize));
    }
    for (flags, kind) in [(0x1100_06c1, 1u16), (0x0b00_06c2, 3)] {
        if found >= max {
            break;
        }
        let at = records.wrapping_add((i32::from(found) * 0x70) as u32);
        let n = x::obj::fb8d30_into(cx, object, flags, (i32::from(max) - i32::from(found)) as u32, at).await;
        if kinds != 0 {
            let from = i32::from(found);
            for k in from..from + i32::from(n) {
                cx.mem_write(kinds.wrapping_add((k * 2) as u32), &kind.to_le_bytes());
            }
        }
        found = found.wrapping_add(n);
    }
    found
}

/// `26e180` (`eax` a set, `ecx` a pointer to a view, stack 0 a mode, stack 1 a pointer to three floats or none,
/// written, stack 2 a pointer to a position record, written, stack 3 a pointer to a word, written): whether the view
/// can stand at the set. Only a set of kind 1 and a view whose heading (`+0x48`, flattened and normalised) is not
/// zero. Mode 3 takes the view's point `+0x60`, mode 1 steps `0.25` of the heading on from it and mode 2 back; any
/// other mode is false. The point is moved `0.15` along the view's up (`+0x54`) in x and y, put in the frame of the
/// set's sector (`+0x18`, `210690`, into the record, whose word `+0xc` becomes the sector) and the set must reach it
/// (`26d290`, which writes the word). The point is the answer through stack 1.
pub async fn dynamic_firing_position_find_test_point(cx: &mut AiCx<'_>, set: u32, view: u32, mode: i16, out: u32, record: u32, word: u32) -> bool {
    let (kind, sector, home, reach) = {
        let b = &l2::firing_set(cx.ai, set).bytes;
        (rd16(b, 2), rd16(b, 0x18), std::array::from_fn::<u32, 4, _>(|k| rd32(b, 0xc + 4 * k)), rd32(b, 0x34))
    };
    if kind != 1 {
        return false;
    }
    let mut v = [0u8; 0x6c];
    cx.mem_read(view, &mut v);
    let mut heading = [rdf(&v, 0x48), rdf(&v, 0x4c), 0.0];
    if !(x::math::f30bf0(cx, &mut heading) > 0.0) {
        return false;
    }
    let anchor = [rdf(&v, 0x60), rdf(&v, 0x64), rdf(&v, 0x68)];
    let mut p = match mode {
        3 => anchor,
        2 => [0, 1, 2].map(|k| anchor[k] - heading[k] * STEP),
        1 => [0, 1, 2].map(|k| heading[k] * STEP + anchor[k]),
        _ => return false,
    };
    p[0] += rdf(&v, 0x54) * NUDGE;
    p[1] += rdf(&v, 0x58) * NUDGE;
    if !x::path::f210690_to(cx, sector as i16, p, record).await {
        return false;
    }
    cx.mem_write(record.wrapping_add(0xc), &sector.to_le_bytes());
    if !x::ai::sector_index_from_point_and_sector(cx, home, record, reach, word).await {
        return false;
    }
    if out != 0 {
        let bytes: Vec<u8> = p.iter().flat_map(|f| f.to_le_bytes()).collect();
        cx.mem_write(out, &bytes);
    }
    true
}

/// `26e370` (`ebx` an object): every firing set made for the object forgets it (its word `+4` becomes none).
pub fn dynamic_firing_set_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    let sets: Vec<Handle> = cx.ai.firing_sets.iter().map(|(h, _)| h).collect();
    for h in sets {
        let Some(set) = cx.ai.firing_sets.get_mut(h) else { continue };
        if rd32(&set.bytes, 4) == object {
            wr32(&mut set.bytes, 4, NONE);
        }
    }
}
