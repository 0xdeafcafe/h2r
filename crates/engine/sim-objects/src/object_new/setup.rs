//! `b8166..b8397`: the type new dispatch and the new object's setup
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Object creation").
//!
//! A refusing type new runs the type delete (`108bf0`), frees the datum and
//! answers none. Otherwise: body `+4` bit 17 is saved at `F+3` (and
//! cleared while the placement's `+18` has bit 1 or 2), the placement's
//! words applied (`ba540`, `ba590`, `be240`), the bounding radii from
//! `d5b60`'s record into `+e4..+f0`, the change colours, the animation
//! (`ba3d0`, when the body names a graph), `bd020`, the location
//! (`bf510`, `b8600`) while the object globals are active, the nodes
//! notice, the wake, `+c0` bit 1, three notices, the definition's effect
//! (`176780`, when `+50` is not none), `2e1e0`, bit 17 restored and
//! `109390`; an object that keeps bit 17 and whose header `+2` bit 0 is
//! clear is deleted again (`b8540`) when `b8820` says so and the placement
//! allows it.

use guest_layout::entry::GuestCall;

use super::addr::*;
use super::{NONE, New, OBJECT_GLOBALS, ONE, body_at, with};
use crate::callout::Callout;
use crate::sse::Sse;

/// `b8127..b8397`, after [`super::blocks::blocks`]: the result.
pub(crate) async fn setup<H: Callout>(h: &mut H, n: &mut New) -> u32 {
    let p = n.placement;
    let object = h.read_u32(n.at(4));
    n.ebx = object;
    let c = GuestCall::new(TYPE_NEW).ebx(object).esi(n.esi).edi(n.edi).args([p, n.at(0xb)]);
    let ok = h.call("object new type new 108a90", c).await.eax & 0xff != 0;

    // `b816b`.
    let off = h.read_u32(n.at(0x14));
    n.esi = off;
    let body = body_at(h, off);
    h.write_u32(n.at(0xc), body);
    if !ok {
        let c = GuestCall::new(TYPE_DELETE).ebx(object).esi(off).edi(n.edi);
        h.call("object new type delete 108bf0", c).await;
        let object = h.read_u32(n.at(4));
        h.call("object new body free bc300", GuestCall::new(BODY_FREE).args([object])).await;
        h.write_u32(n.at(4), NONE);
        return n.finish(h);
    }
    let saved = (h.read_u32(body.wrapping_add(4)) >> 17) as u8 & 1;
    h.write_u8(n.at(3), saved);
    if h.read_u32(p.wrapping_add(0x18)) & 6 != 0 {
        let v = h.read_u32(body.wrapping_add(4)) & 0xfffd_ffff;
        h.write_u32(body.wrapping_add(4), v);
    }
    let word = h.read_u32(p.wrapping_add(0xc));
    h.call("object new placement c ba540", GuestCall::new(PLACEMENT_C).eax(object).ecx(word)).await;
    let word = h.read_u32(p.wrapping_add(0xac));
    let c = GuestCall::new(PLACEMENT_AC).ebx(object).esi(off).edi(n.edi).args([object, word]);
    h.call("object new placement ac ba590", c).await;
    let word = h.read_u32(p.wrapping_add(0x74));
    let at = p.wrapping_add(0x78);
    let c = GuestCall::new(PLACEMENT_74).ecx(at).edx(word).args([object, word, at]);
    h.call("object new placement 74 be240", c).await;

    // `b81cc`: the bounding radii.
    let radii = body_at(h, off);
    n.edi = radii;
    let record = h.call("object new damage info d5b60", GuestCall::new(DAMAGE_INFO).ecx(object)).await.eax;
    let (r1, r2) = if record != 0 {
        (h.read_u32(record.wrapping_add(0x28)), h.read_u32(record.wrapping_add(0x8c)))
    } else {
        (0, 0)
    };
    let one = h.read_u32(ONE);
    // `comiss r, 0` then `ja`: 1.0 for a radius above zero, else zero.
    let (x1, x0) = {
        let mut s = Sse::new();
        let x1 = if s.above(f32::from_bits(r1), 0.0) { one } else { 0 };
        let x0 = if s.above(f32::from_bits(r2), 0.0) { one } else { 0 };
        (x1, x0)
    };
    h.write_u32(radii.wrapping_add(0xe4), r1);
    h.write_u32(radii.wrapping_add(0xe8), r2);
    h.write_u32(radii.wrapping_add(0xec), x1);
    h.write_u32(radii.wrapping_add(0xf0), x0);
    let c = GuestCall::new(CHANGE_COLORS)
        .ebx(object)
        .esi(off)
        .edi(radii)
        .xmm0(u128::from(x0))
        .xmm1(u128::from(x1))
        .xmm2(u128::from(r2))
        .xmm(3, u128::from(one))
        .args([object]);
    h.call("object new change colors be8e0", c).await;

    // `b823a`.
    let word = h.read_u32(p.wrapping_add(0xa8));
    let body = h.read_u32(n.at(0xc));
    n.edi = body;
    h.write_u32(body.wrapping_add(0x24), word);
    let now = body_at(h, off);
    if h.read_u16(now.wrapping_add(0x12a)) != 0xffff {
        h.call("object new animation ba3d0", GuestCall::new(ANIMATION_NEW).eax(object)).await;
    }
    let c = GuestCall::new(REFRESH).esi(off).edi(body).args([object]);
    h.call("object new refresh bd020", c).await;

    // `b826a`: the location while the object globals are active.
    let globals = h.read_u32(OBJECT_GLOBALS);
    if globals != 0 && h.read_u8(globals) != 0 {
        let location = p.wrapping_add(0xbc);
        let at = if h.read_u8(p.wrapping_add(0xb8)) != 0 {
            location
        } else {
            let c = GuestCall::new(LOCATE).ebx(object).esi(off).edi(location).args([object]);
            let al = h.call("object new locate bf510", c).await.eax as u8;
            n.edi = h.read_u32(n.at(0xc));
            h.write_u8(p.wrapping_add(0xb8), al);
            if al == 0 { 0 } else { location }
        };
        let c = GuestCall::new(CONNECT).ebx(object).esi(off).args([object, at]);
        h.call("object new connect b8600", c).await;
    }

    // `b82ad`.
    let c = GuestCall::new(NODES_NOTIFY).eax(object).esi(off).edi(n.edi);
    h.call("object new nodes notify be1d0", c).await;
    h.call("object new wake b7360", GuestCall::new(WAKE).eax(object)).await;
    let on = (h.read_u32(p.wrapping_add(0x18)) >> 5) & 1 != 0;
    let at = n.edi.wrapping_add(0xc0);
    let b = h.read_u8(at);
    h.write_u8(at, if on { b | 2 } else { b & 0xfd });
    let object = h.read_u32(n.at(4));
    n.esi = object;
    let c = GuestCall::new(NOTIFY_A).ebx(n.ebx).esi(object).edi(n.edi).args([object]);
    h.call("object new notify b8890", c).await;
    let c = GuestCall::new(NOTIFY_B).ebx(n.ebx).esi(object).edi(n.edi);
    h.call("object new notify be690", c).await;
    n.ebx = object;
    let c = GuestCall::new(TYPE_NEW_NOTIFY).ebx(object).esi(object).edi(n.edi);
    h.call("object new type notify 108b80", c).await;

    // `b82eb`: the definition's effect.
    let def = h.read_u32(n.at(0x10));
    let effect = h.read_u32(def.wrapping_add(0x50));
    if effect != NONE {
        n.ebx = p.wrapping_add(0x68);
        let c = GuestCall::new(EFFECT_AT)
            .edx(object)
            .ebx(n.ebx)
            .esi(object)
            .edi(n.edi)
            .xmm0(0)
            .args([effect, 0, 0, 0]);
        h.call("object new effect 176780", c).await;
    }
    h.call("object new raster free 2e1e0", GuestCall::new(RASTER_FREE).eax(object)).await;

    // `b8312`: bit 17 back, then the second look.
    let saved = h.read_u8(n.at(3));
    let body = h.read_u32(n.at(0xc));
    n.edi = body;
    let v = h.read_u32(body.wrapping_add(4));
    h.write_u32(body.wrapping_add(4), with(v, 0x2_0000, saved != 0));
    h.call("object new notify 109390", GuestCall::new(NOTIFY_C).edx(object)).await;
    if (h.read_u32(body.wrapping_add(4)) >> 17) & 1 == 0 {
        return n.finish(h);
    }
    let header = h.read_u32(n.at(0x24));
    if h.read_u8(header.wrapping_add(2)) & 1 != 0 {
        return n.finish(h);
    }
    if h.call("object new delete gate b8820", GuestCall::new(DELETE_GATE)).await.eax & 0xff == 0 {
        return n.finish(h);
    }
    let flags = h.read_u32(p.wrapping_add(0x18));
    if flags & 2 != 0 {
        return n.finish(h);
    }
    if flags & 4 != 0 && h.read_u16(body.wrapping_add(0x2c)) == 0xffff {
        return n.finish(h);
    }
    let c = GuestCall::new(DELETE).ebx(n.ebx).esi(object).edi(body).args([object]);
    h.call("object new delete b8540", c).await;
    n.finish(h)
}
