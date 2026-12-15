//! `b7be0..b7ed0`: the new datum's header and body from the placement
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Object creation").
//!
//! The header gets the "new" bit (`+2` bit 3) and the type (`+3`); the
//! body the tag, the identity (`+a4..+ab`, a fresh one from the creation
//! counter when the placement's byte `+b` is `ff`), the five vectors
//! `+64..+a0` and the dword `+a0`, the flags of `+4`, the none fields,
//! the BSP, and `+b3`'s attach delay. A body whose `+4` bit 0 is set has
//! it cleared and, when `b9d20` answers, its attachments made (`bef30`),
//! then `b8b70`.

use guest_layout::entry::GuestCall;
use guest_layout::points;

use super::addr::*;
use super::{BSP_INDEX, NONE, New, OBJECT_GLOBALS, body_at, headers, sx16, with};
use crate::callout::Callout;

/// The placement's vectors copied to the body: (placement, body), twelve
/// bytes each.
const VECTORS: [(u32, u32); 5] = [(0x1c, 0x64), (0x28, 0x70), (0x34, 0x7c), (0x40, 0x88), (0x4c, 0x94)];

/// `b7be0..b7ed0` for the new `handle`. Leaves `ebx` none, `esi` the
/// header and `edi` the body, as retail's registers are at `b7ed0`.
pub(crate) async fn fill<H: Callout>(h: &mut H, n: &mut New, handle: u32) {
    let p = n.placement;
    let off = (handle & 0xffff).wrapping_mul(12);
    let header = headers(h).wrapping_add(off);
    let flags = h.read_u8(header.wrapping_add(2)) | 8;
    n.push(h, 0x10, n.e.edi);
    let body = h.read_u32(header.wrapping_add(8));
    h.write_u8(header.wrapping_add(2), flags);
    h.write_u32(n.at(0x14), off);
    let def = h.read_u32(n.at(0x10));
    let ty = h.read_u8(def);
    h.write_u8(header.wrapping_add(3), ty);
    let tag = h.read_u32(p);
    h.write_u32(body, tag);
    let identity = h.read_u8(p.wrapping_add(0xb));
    h.write_u32(n.at(0x24), header);
    h.write_u8(n.at(3), 0);
    if identity == 0xff {
        let ty = sx16(h.read_u16(def));
        let globals = h.read_u32(OBJECT_GLOBALS);
        let count = h.read_u32(globals.wrapping_add(0x18)).wrapping_add(1);
        h.write_u32(globals.wrapping_add(0x18), count);
        h.write_u8(body.wrapping_add(0xaa), ty as u8);
        let bsp = h.read_u8(BSP_INDEX);
        h.write_u8(body.wrapping_add(0xab), 2);
        h.write_u16(body.wrapping_add(0xa8), 0xffff);
        let count = h.read_u32(globals.wrapping_add(0x18));
        h.write_u32(body.wrapping_add(0xa4), count);
        h.write_u16(body.wrapping_add(0x1a), 0xffff);
        h.write_u8(body.wrapping_add(0xae), bsp);
    } else {
        let id = h.read_u32(p.wrapping_add(4));
        h.write_u32(body.wrapping_add(0xa4), id);
        let word = h.read_u32(p.wrapping_add(8));
        h.write_u32(body.wrapping_add(0xa8), word);
        let w = h.read_u16(p.wrapping_add(0x10));
        h.write_u16(body.wrapping_add(0x1a), w);
        h.write_u8(body.wrapping_add(0xae), word as u8);
    }
    n.ebx = NONE;
    for (src, dst) in VECTORS {
        for k in [0, 4, 8] {
            let v = h.read_u32(p.wrapping_add(src + k));
            h.write_u32(body.wrapping_add(dst + k), v);
        }
    }
    let v = h.read_u32(p.wrapping_add(0x58));
    h.write_u32(body.wrapping_add(0xa0), v);
    let on = h.read_u8(p.wrapping_add(0x18)) & 1 != 0;
    let v = h.read_u32(body.wrapping_add(4));
    h.write_u32(body.wrapping_add(4), with(v, 0x400, on));
    let model = h.read_u32(n.at(0xc));
    let has = model != 0 && h.read_u32(model.wrapping_add(0xc)) != NONE;
    let v = h.read_u32(body.wrapping_add(4));
    h.write_u32(body.wrapping_add(4), with(v, 0x200, has));

    // `bf9a0 (ecx object; F+1c, F+18) -> al`, its answer body `+4` bit 31.
    let object = h.read_u32(n.at(4));
    let c = GuestCall::new(FLAG_QUERY).ecx(object).args([n.at(0x1c), n.at(0x18)]);
    let al = h.call("object new flag query bf9a0", c).await.eax & 0xff;

    // `b7d65`.
    let v = h.read_u32(body.wrapping_add(4));
    let v = with(v, 0x8000_0000, al != 0);
    let bsp = h.read_u16(BSP_INDEX);
    let def = h.read_u32(n.at(0x10));
    h.write_u32(body.wrapping_add(4), v);
    h.write_u16(header.wrapping_add(4), 0xffff);
    h.write_u32(body.wrapping_add(0x28), NONE);
    h.write_u16(body.wrapping_add(0x2c), 0xffff);
    h.write_u16(body.wrapping_add(0x2e), bsp);
    h.write_u32(body.wrapping_add(0x60), NONE);
    let b = h.read_u8(p.wrapping_add(0x14));
    h.write_u8(body.wrapping_add(0xb0), b);
    h.write_u32(body.wrapping_add(0x14), NONE);
    h.write_u32(body.wrapping_add(0x0c), NONE);
    h.write_u32(body.wrapping_add(0x10), NONE);
    h.write_u16(body.wrapping_add(0xac), 0xffff);
    h.write_u8(body.wrapping_add(0xaf), 0xff);
    h.write_u8(body.wrapping_add(0x108), 0xff);
    h.write_u8(body.wrapping_add(0x109), 0xff);
    if h.read_u8(def.wrapping_add(2)) & 1 != 0 {
        let v = h.read_u32(body.wrapping_add(4)) | 0x1_0000;
        h.write_u32(body.wrapping_add(4), v);
    }
    let off = h.read_u32(n.at(0x14));
    let moved = body_at(h, off);
    let mut esi = header;
    if h.read_u8(moved.wrapping_add(4)) & 1 != 0 {
        let v = h.read_u32(moved.wrapping_add(4)) & !1;
        h.write_u32(moved.wrapping_add(4), v);
        let object = h.read_u32(n.at(4));
        let al = h.call("object new root flag b9d20", GuestCall::new(ROOT_FLAG).eax(object)).await.eax & 0xff;
        if al != 0 {
            let c = GuestCall::new(ATTACHMENTS).ebx(NONE).esi(object).edi(body).args([object, 0, 1, 0, 0]);
            h.call("object new attachments bef30", c).await;
        }
        let object = h.read_u32(n.at(4));
        h.call("object new announce b8b70", GuestCall::new(ANNOUNCE).esi(object)).await;
        esi = h.read_u32(n.at(0x24));
    }

    // `b7e1d`: the physics and ownership fields, the attach delay.
    let w = h.read_u16(p.wrapping_add(0x70));
    h.write_u16(body.wrapping_add(0xc2), w);
    let v = h.read_u32(p.wrapping_add(0x68));
    h.write_u32(body.wrapping_add(0xc4), v);
    let v = h.read_u32(p.wrapping_add(0x6c));
    h.write_u32(body.wrapping_add(0xc8), v);
    h.write_u8(body.wrapping_add(0xb1), 0xff);
    h.write_u32(body.wrapping_add(0xcc), NONE);
    h.write_u16(body.wrapping_add(0xd0), 0xffff);
    h.write_u16(body.wrapping_add(0xc0), 0);
    let on = (h.read_u32(p.wrapping_add(0x18)) >> 3) & 1 != 0;
    let b = h.read_u8(body.wrapping_add(0xc1));
    h.write_u8(body.wrapping_add(0xc1), if on { b | 1 } else { b & 0xfe });
    h.write_u32(body.wrapping_add(0xb4), NONE);
    h.write_u32(body.wrapping_add(0xd4), NONE);
    h.write_u8(body.wrapping_add(0xd8), 0);
    let w = h.read_u16(p.wrapping_add(0xb0));
    h.write_u16(body.wrapping_add(0xe0), w);
    let w = h.read_u16(p.wrapping_add(0xb2));
    h.write_u16(body.wrapping_add(0xe2), w);
    let ty = h.read_u8(esi.wrapping_add(3));
    let mut delay = 0;
    if (1u32 << (ty & 31)) & 0x80 == 0 {
        let ticks = h.read_u32(h.read_u32(points::GAME_TIME.base).wrapping_add(8));
        if ticks as i32 >= 6 {
            delay = 6;
        }
    }
    h.write_u8(body.wrapping_add(0xb3), delay);
    n.esi = esi;
    n.edi = body;
}
