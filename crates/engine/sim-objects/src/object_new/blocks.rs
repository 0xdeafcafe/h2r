//! `b7ed0..b8166`: the model's counts, its animation graph, the body's
//! eight blocks and the node block's fill (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Object creation").
//!
//! The counts at `F+1c`, `F+18` and `F+20` are the model's `+78` and
//! `+70` (at least 1) and its first region's `+bc`. A model with a graph
//! (`+14`) builds an animation record at `F+28` (`1caed0`), looks the
//! graph up (`1cb0d0`); found, `F+3` is set and `bl` says whether the two
//! node blocks are sized (types outside 5..10, or a machine, control or
//! light fixture whose placement definition's `+bc` has bit 2), then
//! `1cb0a0`. `bc380` sizes `+11c`, `+120`, `+124`, `+114`, `+118`, `+110`,
//! `+10c` and `+128` in that order and `1c3930` checks the tag; the first
//! that fails frees the datum (`bc300`) and the result is none.

use guest_layout::entry::GuestCall;

use super::addr::*;
use super::{NONE, New, body_at, sx16, with};
use crate::callout::Callout;

/// `bc380 (eax object; field, size, align) -> al`; `ret c`.
async fn reserve<H: Callout>(h: &mut H, object: u32, field: u32, size: u32, align: u32) -> bool {
    let c = GuestCall::new(BLOCK_RESERVE).eax(object).args([field, size, align]);
    h.call("object new block reserve bc380", c).await.eax & 0xff != 0
}

/// `b80b8` then `b8387`: `F+b` set, the datum freed, the result none.
async fn fail<H: Callout>(h: &mut H, n: &New, object: u32) {
    h.write_u8(n.at(0xb), 1);
    h.call("object new body free bc300", GuestCall::new(BODY_FREE).args([object])).await;
    h.write_u32(n.at(4), NONE);
}

/// `b7ed0..b8166`. False when a block sizing, the tag check or the node
/// fill failed and the datum is freed. On true `ebx` is the body, `esi`
/// and `edi` what retail holds at the type new.
pub(crate) async fn blocks<H: Callout>(h: &mut H, n: &mut New) -> bool {
    // `b7ed0`.
    let model = h.read_u32(n.at(0xc));
    let mut nodes = false;
    n.ebx &= !0xff;
    h.write_u32(n.at(0x1c), 1);
    h.write_u32(n.at(0x18), 1);
    h.write_u32(n.at(0x20), 0);
    if model != 0 {
        for (field, out) in [(0x78, 0x1c), (0x70, 0x18)] {
            let v = h.read_u32(model.wrapping_add(field));
            if v as i32 >= 1 {
                h.write_u32(n.at(out), v);
            }
        }
        if h.read_u32(model.wrapping_add(0x60)) as i32 > 0 {
            let region = h.read_u32(model.wrapping_add(0x64));
            let v = h.read_u32(region.wrapping_add(0xbc));
            h.write_u32(n.at(0x20), v);
        }
        if h.read_u32(model.wrapping_add(0x14)) != NONE {
            let record = n.at(0x28);
            h.call("object new records init 1caed0", GuestCall::new(RECORDS_INIT).eax(record)).await;
            let model = h.read_u32(n.at(0xc));
            let def = h.read_u32(n.at(0x10));
            let model_tag = h.read_u32(def.wrapping_add(0x38));
            n.edi = h.read_u32(model.wrapping_add(0x14));
            n.esi = record;
            let c = GuestCall::new(GRAPH_FIND).edx(model_tag).ebx(n.ebx).esi(record).edi(n.edi).args([1]);
            let found = h.call("object new graph find 1cb0d0", c).await.eax & 0xff != 0;
            if found {
                let def = h.read_u32(n.at(0x10));
                let bit = 1u32 << (h.read_u8(def) & 31);
                h.write_u8(n.at(3), 1);
                nodes = bit & 0x7e0 == 0;
                if bit & 0x380 != 0 {
                    let placed = h.definition(h.read_u32(n.placement));
                    if h.read_u8(placed.wrapping_add(0xbc)) & 4 != 0 {
                        nodes = true;
                    }
                }
            }
            h.call("object new records release 1cb0a0", GuestCall::new(RECORDS_RELEASE).eax(record)).await;
        }
    }

    // `b7f99`: the eight blocks.
    let def = h.read_u32(n.at(0x10));
    let object = h.read_u32(n.at(4));
    n.edi = def;
    n.esi = object;
    let size = (u32::from(h.read_u16(def.wrapping_add(0x94))) << 3) & 0xffff;
    if !reserve(h, object, 0x11c, size, 0).await {
        fail(h, n, object).await;
        return false;
    }
    let size = h.read_u32(n.at(0x20)).wrapping_mul(8);
    if !reserve(h, object, 0x120, size, 0).await {
        fail(h, n, object).await;
        return false;
    }
    let size = (sx16(h.read_u16(def.wrapping_add(0xac))).wrapping_mul(0x18)) & 0xffff;
    if !reserve(h, object, 0x124, size, 0).await {
        fail(h, n, object).await;
        return false;
    }
    n.edi = h.read_u32(n.at(0x1c));
    if !reserve(h, object, 0x114, n.edi.wrapping_mul(0x34), 0).await {
        fail(h, n, object).await;
        return false;
    }
    let size = h.read_u32(n.at(0x18)).wrapping_mul(10);
    if !reserve(h, object, 0x118, size, 0).await {
        fail(h, n, object).await;
        return false;
    }
    let size = if nodes { n.edi << 5 } else { 0 };
    if !reserve(h, object, 0x110, size, 4).await {
        fail(h, n, object).await;
        return false;
    }
    if nodes {
        n.edi <<= 5;
    }
    let size = if nodes { n.edi } else { 0 };
    if !reserve(h, object, 0x10c, size, 4).await {
        fail(h, n, object).await;
        return false;
    }
    let size = if h.read_u8(n.at(3)) != 0 { 0x90 } else { 0 };
    if !reserve(h, object, 0x128, size, 0).await {
        fail(h, n, object).await;
        return false;
    }
    let tag = h.read_u32(n.placement);
    if h.call("object new tag ready 1c3930", GuestCall::new(TAG_READY).ecx(tag)).await.eax & 0xff == 0 {
        fail(h, n, object).await;
        return false;
    }

    // `b80bf`: the graph's record and the node fill.
    let body = body_at(h, h.read_u32(n.at(0x14)));
    n.ebx = body;
    if h.read_u8(n.at(3)) == 0 {
        h.write_u8(body.wrapping_add(0xb3), 0);
    } else {
        let record = sx16(h.read_u16(body.wrapping_add(0x12a))).wrapping_add(body);
        let r = h.call("object new record init 1cafc0", GuestCall::new(RECORD_INIT).eax(record)).await.eax;
        let model = h.read_u32(n.at(0xc));
        let def = h.read_u32(n.at(0x10));
        let model_tag = h.read_u32(def.wrapping_add(0x38));
        n.edi = h.read_u32(model.wrapping_add(0x14));
        n.esi = r;
        let c = GuestCall::new(GRAPH_FIND).edx(model_tag).ebx(body).esi(r).edi(n.edi).args([1]);
        let found = h.call("object new graph find 1cb0d0", c).await.eax & 0xff != 0;
        let v = h.read_u32(body.wrapping_add(4));
        h.write_u32(body.wrapping_add(4), with(v, 0x800, found));
    }
    let def = h.read_u32(n.at(0x10));
    if h.read_u32(def.wrapping_add(0x94)) as i32 > 0 {
        let bytes = sx16(h.read_u16(body.wrapping_add(0x11c)));
        if (bytes as i32) < 0 {
            // `rep stosd` with a sign-extended count: retail writes past
            // the body until it faults.
            logging::gap!((), "object new b7b40: node block size {bytes:#x} is negative; the fill would run off the body");
            let object = h.read_u32(n.at(4));
            fail(h, n, object).await;
            return false;
        }
        let start = sx16(h.read_u16(body.wrapping_add(0x11e))).wrapping_add(body);
        let words = ((bytes >> 3) << 3) >> 2;
        for i in 0..words {
            h.write_u32(start.wrapping_add(4 * i), NONE);
        }
        n.edi = start.wrapping_add(4 * words);
    }
    true
}
