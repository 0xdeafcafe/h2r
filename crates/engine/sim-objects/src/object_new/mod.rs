//! Object creation `b7b40` (`CREATURE_PROBE_OBJECT_NEW`), as a typed
//! kernel over a [`Callout`] host (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Object creation"). `b7b40 (placement: stack 0) -> eax`; `ret 4`: the
//! new object's handle, or none.
//!
//! Every callee stays a guest call, made with the registers retail holds
//! there that the callee reads (the live-in table's masks) and at the
//! `ESP` retail's call gives it. The frame is retail's and lives in guest
//! memory: callees get pointers into it (`F+b`, `F+18`, `F+1c`, `F+28`),
//! so each local is written and read back where retail keeps it.
//!
//! Frame, with `E` the entry `ESP` and `F = E - b8` (`sub esp, b8`): the
//! saved `ebx`, `ebp`, `esi`, `edi` at `F-4`, `F-8`, `F-c`, `F-10`, pushed
//! in that order (the last two only once retail reaches its pushes); the
//! byte `F+3` (the graph was found, later body `+4` bit 17); the result at
//! `F+4`; the byte `F+b` (a block sizing failed, handed to `108a90`); the
//! model definition (later the body) at `F+c`; the definition at `F+10`;
//! the header offset at `F+14`; the model's `+70`, `+78` and region counts
//! at `F+18`, `F+1c`, `F+20`; the header at `F+24`; the animation record
//! `1caed0` builds at `F+28`.
//!
//! | Stage | Retail | Module | Guest calls |
//! |---|---|---|---|
//! | definition, allocation | `b7b40..b7be0` | here | `108a40`, `146bf0`, `bc280` |
//! | header and body from the placement | `b7be0..b7ed0` | [`fill`] | `bf9a0`, `b9d20`, `bef30`, `b8b70` |
//! | model counts, graph, blocks, node fill | `b7ed0..b8166` | [`blocks`] | `1caed0`, `1cb0d0`, `1cb0a0`, `bc380` (eight), `1c3930`, `1cafc0`, `1cb0d0`, `bc300` |
//! | type new and setup | `b8166..b8397` | [`setup`] | `108a90`, `108bf0`, `bc300`, `ba540`, `ba590`, `be240`, `d5b60`, `be8e0`, `ba3d0`, `bd020`, `bf510`, `b8600`, `be1d0`, `b7360`, `b8890`, `be690`, `108b80`, `176780`, `2e1e0`, `109390`, `b8820`, `b8540` |

use guest_layout::entry::GuestCall;
use guest_layout::points;

use crate::callout::Callout;

pub mod blocks;
pub mod fill;
pub mod setup;

/// The guest functions the kernel calls, by address.
pub mod addr {
    use guest_layout::points;

    pub const FIXUP: u32 = points::OBJECT_PLACEMENT_FIXUP.base;
    pub const KIND_PREPARE: u32 = points::OBJECT_NEW_KIND_PREPARE.base;
    pub const ALLOC: u32 = points::OBJECT_BODY_ALLOC.base;
    pub const FLAG_QUERY: u32 = points::OBJECT_NEW_FLAG_QUERY.base;
    pub const ROOT_FLAG: u32 = points::OBJECT_ROOT_FLAG.base;
    pub const ATTACHMENTS: u32 = points::OBJECT_ATTACHMENTS.base;
    pub const ANNOUNCE: u32 = points::OBJECT_ANNOUNCE.base;
    pub const RECORDS_INIT: u32 = points::ANIMATION_RECORDS_INIT.base;
    pub const GRAPH_FIND: u32 = points::ANIMATION_GRAPH_FIND.base;
    pub const RECORDS_RELEASE: u32 = points::ANIMATION_RECORDS_RELEASE.base;
    pub const BLOCK_RESERVE: u32 = points::OBJECT_BLOCK_RESERVE.base;
    pub const TAG_READY: u32 = points::OBJECT_NEW_TAG_READY.base;
    pub const RECORD_INIT: u32 = points::ANIMATION_RECORD_INIT.base;
    pub const TYPE_NEW: u32 = points::OBJECT_TYPE_NEW.base;
    pub const TYPE_DELETE: u32 = points::OBJECT_TYPE_DELETE.base;
    pub const BODY_FREE: u32 = points::OBJECT_BODY_FREE.base;
    pub const PLACEMENT_C: u32 = points::OBJECT_PLACEMENT_C_APPLY.base;
    pub const PLACEMENT_AC: u32 = points::OBJECT_PLACEMENT_AC_APPLY.base;
    pub const PLACEMENT_74: u32 = points::OBJECT_PLACEMENT_74_APPLY.base;
    pub const DAMAGE_INFO: u32 = points::DAMAGE_INFO.base;
    pub const CHANGE_COLORS: u32 = points::OBJECT_CHANGE_COLORS.base;
    pub const ANIMATION_NEW: u32 = points::OBJECT_ANIMATION_NEW.base;
    pub const REFRESH: u32 = points::OBJECT_REFRESH.base;
    pub const LOCATE: u32 = points::OBJECT_LOCATE.base;
    pub const CONNECT: u32 = points::OBJECT_CONNECT.base;
    pub const NODES_NOTIFY: u32 = points::OBJECT_NODES_NOTIFY.base;
    pub const WAKE: u32 = points::OBJECT_WAKE.base;
    pub const NOTIFY_A: u32 = points::OBJECT_NEW_NOTIFY_A.base;
    pub const NOTIFY_B: u32 = points::OBJECT_NEW_NOTIFY_B.base;
    pub const TYPE_NEW_NOTIFY: u32 = points::OBJECT_TYPE_NEW_NOTIFY.base;
    pub const EFFECT_AT: u32 = points::EFFECT_AT_OBJECT.base;
    pub const RASTER_FREE: u32 = points::OBJECT_RASTER_ENTRIES_FREE.base;
    pub const NOTIFY_C: u32 = points::OBJECT_NEW_NOTIFY_C.base;
    pub const DELETE_GATE: u32 = points::OBJECT_NEW_DELETE_GATE.base;
    pub const DELETE: u32 = points::OBJECT_DELETE.base;
}
use addr::*;

/// Every guest function the kernel calls.
pub const GUEST_CALLS: [u32; 35] = [
    FIXUP,
    KIND_PREPARE,
    ALLOC,
    FLAG_QUERY,
    ROOT_FLAG,
    ATTACHMENTS,
    ANNOUNCE,
    RECORDS_INIT,
    GRAPH_FIND,
    RECORDS_RELEASE,
    BLOCK_RESERVE,
    TAG_READY,
    RECORD_INIT,
    TYPE_NEW,
    TYPE_DELETE,
    BODY_FREE,
    PLACEMENT_C,
    PLACEMENT_AC,
    PLACEMENT_74,
    DAMAGE_INFO,
    CHANGE_COLORS,
    ANIMATION_NEW,
    REFRESH,
    LOCATE,
    CONNECT,
    NODES_NOTIFY,
    WAKE,
    NOTIFY_A,
    NOTIFY_B,
    TYPE_NEW_NOTIFY,
    EFFECT_AT,
    RASTER_FREE,
    NOTIFY_C,
    DELETE_GATE,
    DELETE,
];

pub(crate) const NONE: u32 = u32::MAX;
/// `sub esp, b8`: the locals below the entry `ESP`.
pub const LOCALS: u32 = 0xb8;
/// The frame below the entry `ESP` once all four registers are saved.
pub const FRAME: u32 = LOCALS + 0x10;
/// The type descriptors, `[468630 + 4 * type]`; retail's table holds 13.
pub const TYPES: u32 = 0x0046_8630;
/// How many descriptors [`TYPES`] holds.
pub const TYPE_COUNT: u32 = 13;
/// The object globals' pointer: `+18` the creation counter, byte `+0` its
/// active latch.
pub const OBJECT_GLOBALS: u32 = 0x004d_e2f4;
/// The loaded BSP index (a byte, read as a word too).
pub const BSP_INDEX: u32 = 0x0046_86c4;
/// `[45dbc0]`: binary32 1.0.
pub const ONE: u32 = 0x0045_dbc0;
/// The objects array's data pointer (`+44`).
const DATA: u32 = 0x44;

/// The entry's registers: `esp` locates the frame, the four callee-saved
/// ones are what retail saves there and what the early callees see.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub esp: u32,
    pub ebx: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// The creation in flight: the frame, the placement and retail's `ebx`,
/// `esi` and `edi` where a callee reads them.
pub(crate) struct New {
    pub e: Entry,
    /// `F`: the entry `ESP` less [`LOCALS`].
    pub f: u32,
    /// `ebp`: the placement.
    pub placement: u32,
    pub ebx: u32,
    pub esi: u32,
    pub edi: u32,
}

impl New {
    /// `F + off`.
    pub fn at(&self, off: u32) -> u32 {
        self.f.wrapping_add(off)
    }

    /// `F - off`.
    pub fn below(&self, off: u32) -> u32 {
        self.f.wrapping_sub(off)
    }

    /// The result slot `F+4`.
    pub fn handle<H: Callout>(&self, h: &H) -> u32 {
        h.read_u32(self.at(4))
    }

    /// `push r`: the saved register at `F - off`, and the calls after it
    /// go below it.
    pub fn push<H: Callout>(&self, h: &mut H, off: u32, v: u32) {
        h.write_u32(self.below(off), v);
        h.enter(self.below(off));
    }

    /// What retail returns: the result slot.
    pub fn finish<H: Callout>(&self, h: &H) -> u32 {
        self.handle(h)
    }
}

/// `[[objects] + 44]`: the objects array's headers.
pub(crate) fn headers<H: Callout>(h: &H) -> u32 {
    h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA))
}

/// The body the header at offset `off` names, read again as retail does
/// after each callee that may move it.
pub(crate) fn body_at<H: Callout>(h: &H, off: u32) -> u32 {
    h.read_u32(headers(h).wrapping_add(off).wrapping_add(8))
}

pub(crate) fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `v` with `bits` set (`on`) or cleared.
pub(crate) fn with(v: u32, bits: u32, on: bool) -> u32 {
    if on { v | bits } else { v & !bits }
}

/// `b7b40 (placement: stack 0) -> eax`; `ret 4`. The new object's handle,
/// or none for a placement with no definition, a failed allocation, a
/// failed block sizing or tag check, or a type new that refuses.
pub async fn object_new<H: Callout>(h: &mut H, e: Entry) -> u32 {
    let f = e.esp.wrapping_sub(LOCALS);
    let placement = h.read_u32(e.esp.wrapping_add(4));
    let mut n = New { e, f, placement, ebx: e.ebx, esi: e.esi, edi: e.edi };
    n.push(h, 4, e.ebx);
    n.push(h, 8, e.ebp);
    let skip_fixup = h.read_u8(placement.wrapping_add(0x18)) & 0x10 != 0;
    h.write_u32(n.at(4), NONE);
    h.write_u8(n.at(0xb), 0);
    if !skip_fixup {
        if h.read_u32(placement) == NONE {
            return n.finish(h);
        }
        n.ebx = placement;
        let c = GuestCall::new(FIXUP).ebx(placement).esi(n.esi).edi(n.edi);
        h.call("object new fixup 108a40", c).await;
    }

    // `b7b73`: the definition (re-read after the fixup) and its type.
    let tag = h.read_u32(placement);
    if tag == NONE {
        return n.finish(h);
    }
    let def = h.definition(tag);
    let ty = sx16(h.read_u16(def));
    h.write_u32(n.at(0x10), def);
    let model_tag = h.read_u32(def.wrapping_add(0x38));
    n.push(h, 0xc, e.esi);
    if ty >= TYPE_COUNT {
        // Retail reads a descriptor past its table.
        return logging::gap!(n.finish(h), "object new b7b40: type {ty:#x} of tag {tag:#x} is past the 13 descriptors at 0x468630");
    }
    let desc = h.read_u32(TYPES.wrapping_add(ty.wrapping_mul(4)));
    h.write_u32(n.at(0xc), 0);
    if model_tag != NONE {
        let model = h.definition(model_tag);
        h.write_u32(n.at(0xc), model);
    }
    let bit = 1u32 << (ty & 31);
    if bit & 0x1883 != 0 {
        let c = GuestCall::new(KIND_PREPARE).ecx(ty).edx(bit).ebx(n.ebx).esi(desc).edi(n.edi);
        h.call("object new kind prepare 146bf0", c).await;
    }

    // `b7bd4`: the datum and its zeroed body.
    let size = u32::from(h.read_u16(desc.wrapping_add(8)));
    n.esi = desc;
    let handle = h.call("object new allocate bc280", GuestCall::new(ALLOC).args([size])).await.eax;
    h.write_u32(n.at(4), handle);
    if handle == NONE {
        return n.finish(h);
    }
    fill::fill(h, &mut n, handle).await;
    if !blocks::blocks(h, &mut n).await {
        return n.finish(h);
    }
    setup::setup(h, &mut n).await
}
