//! The unit's eye point `cafc0` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`. `cafc0 (eax: out vector, ecx: object)`; no stack
//! arguments, `ret 0`.
//!
//! The frame is retail's: `sub esp, 0xa4` and four pushes, so the locals
//! `[esp + n]` lie at `frame + n`, `frame = entry esp - 0xb4`. A guest
//! callee that reads or writes a local is handed that address.
//!
//! | Object | Eye |
//! |---|---|
//! | no parent, a biped (type 0, flags `+10a` bit 2 clear) | the world position raised by the blend of the standing and crouching eye heights (definition `+218`, `+21c`) by the crouch `+2c4` (0 when the crouch is forced), scaled by `+a0`; then pulled along the way to the seat's point by two collision queries |
//! | no parent, any other | the marker the owner's marker word `+1fc` selects in this object's definition (`+1cc`, records of `0xb0` bytes, name at `+8`), or the marker `0x4000095` |
//! | a parent | the parent's position (`b9ef0`), then, when this object's marker word `+1fc` is set, the marker the parent's definition names at `+60` of the record |
//!
//! The callees stay guest calls: the world position `b9dd0` and the crouch
//! test `e0dc0` are typed entries reached through their hooks; `11d090`,
//! `df380`, `30bf0` and `b9ef0` are lifted; the collision query `1697c0` and
//! the marker lookup `b8d30` are the Rust ports, reached through their hooks.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};

/// `sub esp, 0xa4` plus four pushes.
pub const FRAME: u32 = 0xb4;
/// `(object: eax) -> al`, the biped's forced crouch (`BIPED_CROUCH_FORCED`).
pub const CROUCH_FORCED: u32 = 0x000e_0dc0;
/// `(ecx: vector, edx: out)`; keeps `ecx` and `edx`.
pub const CROSS: u32 = 0x0011_d090;
/// `(eax: object; stack: position, vector, vector)`.
pub const EYE_SHIFT: u32 = 0x000d_f380;
/// `(eax: vector) -> xmm0`, the normalise.
pub const NORMALIZE: u32 = 0x0003_0bf0;
/// `(eax: parent, ecx: out)`, a child's world position.
pub const CHILD_POSITION: u32 = 0x000b_9ef0;
/// `(flags, start, delta, ignore, ignore, out) -> al`, the collision query.
pub const QUERY: u32 = 0x0016_97c0;
/// `(stack: object, name, count; ebx: out) -> ax`, the marker lookup `b8d30`.
pub const MARKER: u32 = 0x000b_8d30;
/// The query's flags, the immediate at `cb167`.
pub const QUERY_FLAGS: u32 = 0x0480_8c2d;
/// The marker named when no owner marker applies.
pub const DEFAULT_MARKER: u32 = 0x0400_0095;
/// `[445634]`, the pull length scale.
pub const PULL: u32 = 0x0044_5634;
/// `[45dc84]`, the hit fraction's scale.
pub const HIT_SCALE: u32 = 0x0045_dc84;
/// `[45dc1c]`, the hit point's back-off.
pub const BACK_OFF: u32 = 0x0045_dc1c;

/// `cafc0`. `entry_esp` is the entry's `esp` (the return address's slot).
pub async fn eye<H: Callout>(h: &mut H, entry_esp: u32, out: u32, object: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let ob = h.body(Datum(object));
    let def = h.definition(h.read_u32(ob));
    h.write_u32(s.wrapping_add(0x40), def);
    let parent = h.read_u32(ob.wrapping_add(0x14));
    if parent != NONE {
        return child(h, s, out, ob, parent).await;
    }
    let bit2 = (h.read_u8(ob.wrapping_add(0x10a)) >> 2) & 1 != 0;
    if bit2 || h.read_u8(ob.wrapping_add(0xaa)) != 0 {
        return seated(h, s, out, object, ob, def).await;
    }
    biped(h, s, out, object, ob, def).await;
}

/// The marker lookup into the frame's record at `s + 0x44`, whose position
/// (`+0x60`) is copied to `out`. `eax` and `ecx` are what retail leaves
/// there (`cl` is zero).
async fn marker<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, name: u32, eax: u32, ecx: u32) {
    let c = GuestCall::new(MARKER).eax(eax).ecx(ecx & !0xff).ebx(s.wrapping_add(0x44)).args([object, name, 1]);
    h.call("eye marker b8d30", c).await;
    for i in 0..3 {
        let v = h.read_u32(s.wrapping_add(0xa4 + 4 * i));
        h.write_u32(out.wrapping_add(4 * i), v);
    }
}

/// An object with a parent.
async fn child<H: Callout>(h: &mut H, s: u32, out: u32, ob: u32, parent: u32) {
    h.call("eye child position b9ef0", GuestCall::new(CHILD_POSITION).eax(parent).ecx(out)).await;
    let word = h.read_u16(ob.wrapping_add(0x1fc));
    if word == 0xffff {
        return;
    }
    let pb = h.body(Datum(parent));
    let pdef = h.definition(h.read_u32(pb));
    let table = h.read_u32(pdef.wrapping_add(0x1cc));
    let record = table.wrapping_add((i32::from(word as i16) as u32).wrapping_mul(0xb0));
    let name = h.read_u32(record.wrapping_add(0x60));
    if h.read_u8(pb.wrapping_add(0xaa)) == 1 && name == 0 {
        return;
    }
    marker(h, s, out, parent, name, record, name).await;
}

/// A parentless object that is not a free biped: through its owner's marker.
async fn seated<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, ob: u32, def: u32) {
    let owner = h.read_u32(ob.wrapping_add(0x24c));
    if owner == NONE {
        // `ecx` is the tag table's pointer.
        let table = h.read_u32(0x004e_3b44);
        return marker(h, s, out, object, DEFAULT_MARKER, NONE, table).await;
    }
    let word = h.read_u16(h.body(Datum(owner)).wrapping_add(0x1fc));
    if word == 0xffff {
        // `ecx` is the owner's slot times three, `eax` the all-ones word.
        let slot3 = (owner & 0xffff).wrapping_mul(3);
        return marker(h, s, out, object, DEFAULT_MARKER, NONE, slot3).await;
    }
    let markers = h.read_u32(def.wrapping_add(0x1cc));
    let record = markers.wrapping_add((i32::from(word as i16) as u32).wrapping_mul(0xb0));
    let name = h.read_u32(record.wrapping_add(8));
    marker(h, s, out, object, name, def, markers).await;
}

/// A free biped.
async fn biped<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, ob: u32, def: u32) {
    let at = |n: u32| s.wrapping_add(n);
    h.call("eye world position b9dd0", GuestCall::new(addr::WORLD_POSITION).eax(object).esi(out)).await;
    let forced = h.call("eye crouch forced e0dc0", GuestCall::new(CROUCH_FORCED).eax(object)).await.eax as u8;
    let crouch = if forced != 0 { 0.0 } else { h.f32_at(ob.wrapping_add(0x2c4)) };
    let one = h.f32_at(ONE);
    let blend = (one - crouch) * h.f32_at(def.wrapping_add(0x218)) + h.f32_at(def.wrapping_add(0x21c)) * crouch;
    let z = blend * h.f32_at(ob.wrapping_add(0xa0)) + h.f32_at(out.wrapping_add(8));
    h.put_f32(out.wrapping_add(8), z);
    for i in 0..3 {
        let p = h.read_u32(out.wrapping_add(4 * i));
        h.write_u32(at(0x10 + 4 * i), p);
        let v = h.read_u32(ob.wrapping_add(0x168 + 4 * i));
        h.write_u32(at(0x1c + 4 * i), v);
    }
    h.write_u16(at(0x68), 0xffff);
    h.call("eye cross 11d090", GuestCall::new(CROSS).ecx(at(0x1c)).edx(at(0x28))).await;
    let shift = GuestCall::new(EYE_SHIFT).eax(object).args([at(0x10), at(0x1c), at(0x28)]);
    h.call("eye shift df380", shift).await;
    for i in 0..3 {
        let d = h.f32_at(at(0x10 + 4 * i)) - h.f32_at(out.wrapping_add(4 * i));
        h.put_f32(at(0x34 + 4 * i), d);
    }
    let length = f32::from_bits(h.call("eye normalise 30bf0", GuestCall::new(NORMALIZE).eax(at(0x34))).await.xmm0 as u32);
    // `comiss`, `jbe`: an unordered or small length ends the call.
    if !(length > h.f32_at(ZERO)) {
        return;
    }
    // The pull: the unit vector scaled, a query from the position along it.
    let pull = h.f32_at(PULL);
    for i in 0..3 {
        let v = h.f32_at(at(0x34 + 4 * i)) * pull;
        h.put_f32(at(0x1c + 4 * i), v);
    }
    let query = |start: u32, delta: u32| GuestCall::new(QUERY).args([QUERY_FLAGS, start, delta, NONE, NONE, at(0x44)]);
    let hit = h.call("eye query 1697c0", query(out, at(0x1c))).await.eax as u8 != 0;
    if hit {
        let t = h.f32_at(at(0x48)) * h.f32_at(HIT_SCALE);
        for i in 0..3 {
            let v = h.f32_at(at(0x1c + 4 * i)) * t + h.f32_at(out.wrapping_add(4 * i));
            h.put_f32(at(0x28 + 4 * i), v);
        }
    } else {
        for i in 0..3 {
            let v = h.read_u32(at(0x4c + 4 * i));
            h.write_u32(at(0x28 + 4 * i), v);
        }
    }
    let back = h.call("eye query 1697c0", query(at(0x28), at(0x34))).await.eax as u8 != 0;
    // The unchanged position: the saved copy.
    let keep = |h: &mut H| {
        for i in 0..3 {
            let v = h.read_u32(at(0x10 + 4 * i));
            h.write_u32(out.wrapping_add(4 * i), v);
        }
    };
    if !back {
        return keep(h);
    }
    let f = |h: &H, n: u32| h.f32_at(at(n));
    let (n1, n2, n3) = (f(h, 0x34), f(h, 0x38), f(h, 0x3c));
    let a = f(h, 0x4c) - f(h, 0x28);
    let b = f(h, 0x10) - f(h, 0x28);
    let c = f(h, 0x18) - f(h, 0x30);
    let d = f(h, 0x54) - f(h, 0x30);
    let e = f(h, 0x50) - f(h, 0x2c);
    let g = f(h, 0x14) - f(h, 0x2c);
    let beyond = d * n3 + e * n2 + a * n1;
    let eps = h.f32_at(BACK_OFF);
    let before = c * n3 + g * n2 + b * n1 + eps;
    if !(before > beyond) {
        return keep(h);
    }
    let x = f(h, 0x4c) - n1 * eps;
    let y = f(h, 0x50) - n2 * eps;
    let z = f(h, 0x54) - n3 * eps;
    h.put_f32(out, x);
    h.put_f32(out.wrapping_add(4), y);
    h.put_f32(out.wrapping_add(8), z);
}
