//! The per-object updates `bc470` (pre-physics) and `bc820` (post-physics)
//! and the type dispatchers `108cd0` (slot `+44`), `109050` (`+6c`) and
//! `1090d0` (`+70`), as typed kernels over an [`UpdateHost`]
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Per-object updates and
//! type dispatchers").
//!
//! Each transcribes its retail body: the same reads and writes in the same
//! order, every callee a guest call made with retail's registers at
//! retail's `ESP`. `E` is a kernel's entry `ESP` (the return address); a
//! call is made with `ESP` at `low` before its arguments, so `low` is `E`
//! less the bytes retail pushed (its frame). The two updates recurse into
//! the children (body `+10`, then each child's next sibling `+c`) as Rust,
//! at the child's retail `E`; `bc820` runs `108cd0` as Rust the same way.
//! A type slot is the indirect call through the level's descriptor.
//!
//! The caller-saved registers retail passes a callee are tracked in
//! [`Scratch`]: `eax` always (each callee answers one), `ecx` and `edx`
//! until a guest callee leaves its own in them, after which a call leaves
//! them unset (the CPU then holds the callee's, as retail's would).
//!
//! | Kernel | Retail | Frame | Guest calls |
//! |---|---|---|---|
//! | [`pre`] | `(object: stack 0) -> al`; `ret 4` | `10` | `bba20`, `a9570`, `1cd4e0`, `108c60`, `d5de0`, `be8e0`, `1ced00` |
//! | [`post`] | `(object: stack 0)`; `ret 4` | `2c` (`30` at `1d3920`) | `bc5e0`, `bd090`, `1d3920`, `bdef0`, `bef30`, `be1d0` |
//! | [`type_post_update`] | `(object: edi)`; `ret` | `4` | slot `+44 (object)` |
//! | [`type_pose`] | `(object: ebx, s0, s1, s2)`; `ret c` | `c` | slot `+6c (object, s0, s1, s2)` |
//! | [`type_after_root`] | `(object: ebx, matrix)`; `ret 4` | `c` | slot `+70 (object, matrix)` |

use std::future::Future;
use std::pin::Pin;

use guest_layout::entry::{GuestCall, Regs};
use guest_layout::points;

use crate::object_walks::DESCRIPTORS;

/// `bba20 (eax object)`: wake the object's root for the post walk.
pub const WAKE_FOR_POST: u32 = points::OBJECT_WAKE_FOR_POST.base;
/// `a9570 (eax object)`: the replicated transform.
pub const REPLICATED_TRANSFORM: u32 = points::OBJECT_REPLICATED_TRANSFORM.base;
/// `1cd4e0 (esi block) -> al`: the animation block's timers.
pub const ANIMATION_TICK: u32 = points::OBJECT_ANIMATION_TICK.base;
/// `108c60 (object) -> al`; `ret 4`: the type update dispatcher.
pub const TYPE_UPDATE: u32 = points::OBJECT_TYPE_UPDATE.base;
/// `d5de0 (object) -> al`; `ret 4`: the damage update.
pub const DAMAGE_UPDATE: u32 = points::OBJECT_DAMAGE_UPDATE.base;
/// `be8e0 (object) -> al`; `ret 4`: the change colours.
pub const CHANGE_COLORS: u32 = points::OBJECT_CHANGE_COLORS.base;
/// `1ced00 (edi record)`: the physics component's pre-physics step.
pub const COMPONENT_PRE_UPDATE: u32 = points::PHYSICS_COMPONENT_PRE_UPDATE.base;
/// `bc5e0 (object)`; `ret 4`: the component's transform into the object.
pub const COMPONENT_TRANSFORM: u32 = points::OBJECT_COMPONENT_TRANSFORM.base;
/// `bd090 (object)`; `ret 4`: the node matrices.
pub const NODE_MATRICES: u32 = points::OBJECT_NODE_MATRICES.base;
/// `1d3920 (record, mask, 0)`; `ret c`: the component's nodes.
pub const COMPONENT_NODES: u32 = points::PHYSICS_COMPONENT_NODES.base;
/// `bdef0 (object) -> al`; `ret 4`: the bounds.
pub const BOUNDS: u32 = points::OBJECT_BOUNDS.base;
/// `bef30 (object, 1, 1, 0, 0)`; `ret 14`: the attachments.
pub const ATTACHMENTS: u32 = points::OBJECT_ATTACHMENTS.base;
/// `be1d0 (eax object)`: the node matrices' notify.
pub const NODES_NOTIFY: u32 = points::OBJECT_NODES_NOTIFY.base;

/// Every guest function the kernels call by address; the type slots are
/// indirect, through the descriptors.
pub const GUEST_CALLS: [u32; 13] = [
    WAKE_FOR_POST,
    REPLICATED_TRANSFORM,
    ANIMATION_TICK,
    TYPE_UPDATE,
    DAMAGE_UPDATE,
    CHANGE_COLORS,
    COMPONENT_PRE_UPDATE,
    COMPONENT_TRANSFORM,
    NODE_MATRICES,
    COMPONENT_NODES,
    BOUNDS,
    ATTACHMENTS,
    NODES_NOTIFY,
];

/// `bc470`'s frame below `E`: `ebx`, `esi`, `edi`, `ebp` saved.
pub const PRE_FRAME: u32 = 0x10;
/// `bc820`'s: `sub esp, 20` (the node mask), then `ebp`, `esi`, `edi`.
pub const POST_FRAME: u32 = 0x2c;
/// `bc820`'s at `1d3920`: `ebx` saved too.
pub const POST_COMPONENT_FRAME: u32 = 0x30;
/// `bc820`'s node mask: `E-20`, eight dwords.
pub const POST_MASK: u32 = 0x20;
/// `108cd0`'s: `esi` saved (only when the list is not empty).
pub const TYPE_POST_FRAME: u32 = 4;
/// `109050`'s and `1090d0`'s: `ebp`, `esi`, `edi` saved.
pub const DISPATCH_FRAME: u32 = 0xc;

const NONE: u32 = u32::MAX;
/// The objects' and the physics components' data pointer.
const DATA: u32 = 0x44;
const HEADER_BYTES: u32 = 12;
const HEADER_FLAGS: u32 = 2;
const HEADER_KIND: u32 = 3;
const HEADER_BODY: u32 = 8;
const NEXT_SIBLING: u32 = 0xc;
const FIRST_CHILD: u32 = 0x10;
const BODY_KIND: u32 = 0xaa;
const TIMER: u32 = 0xb3;
const COMPONENT: u32 = 0xb4;
const PHYSICS_FLAGS: u32 = 0xc0;
const REPLICATED: u32 = 0xd8;
const NODE_BYTES: u32 = 0x114;
const ANIMATION: u32 = 0x12a;
/// The animation block's word `bc470` tests before `1cd4e0`.
const ANIMATION_STATE: u32 = 0x68;
const COMPONENT_BYTES: u32 = 0xa0;
const COMPONENT_FLAGS: u32 = 4;
/// The game globals' network mode byte (`[[4e6948]+c]`).
const MODE: u32 = 0xc;
/// A descriptor's ancestry list (descriptor pointers, null-terminated).
const ANCESTRY: u32 = 0x84;
const POST_SLOT: u32 = 0x44;
const POSE_SLOT: u32 = 0x6c;
const AFTER_ROOT_SLOT: u32 = 0x70;
/// One node matrix record, the unit of `bc820`'s node mask.
const NODE_RECORD: u32 = 52;

/// Guest memory and guest calls.
pub trait UpdateHost: Send {
    fn read_u8(&self, at: u32) -> u8;
    fn read_u16(&self, at: u32) -> u16;
    fn read_u32(&self, at: u32) -> u32;
    fn write_u8(&mut self, at: u32, v: u8);
    fn write_u32(&mut self, at: u32, v: u32);
    /// Calls the guest function `c.target` with `ESP` at `low` before the
    /// call's arguments are pushed; the registers it answers in.
    fn call(&mut self, what: &'static str, low: u32, c: GuestCall) -> impl Future<Output = Regs> + Send;
}

/// The caller-saved registers as retail holds them; `None` is a register
/// a guest callee left its own value in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scratch {
    pub eax: u32,
    pub ecx: Option<u32>,
    pub edx: Option<u32>,
}

impl Scratch {
    /// After a guest call: its `eax`, and leftovers in `ecx` and `edx`.
    fn after(r: Regs) -> Self {
        Scratch { eax: r.eax, ecx: None, edx: None }
    }

    /// `c` with `eax`, and `ecx` and `edx` where known.
    fn on(&self, c: GuestCall) -> GuestCall {
        let c = c.eax(self.eax);
        let c = match self.ecx {
            Some(v) => c.ecx(v),
            None => c,
        };
        match self.edx {
            Some(v) => c.edx(v),
            None => c,
        }
    }
}

/// `r` with its low byte `v`.
fn low_byte(r: u32, v: u8) -> u32 {
    (r & !0xff) | u32::from(v)
}

/// An optional register with its low byte `v` (a leftover stays one).
fn low_byte_of(r: Option<u32>, v: u8) -> Option<u32> {
    r.map(|r| low_byte(r, v))
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// `bc470 (object) -> al`; `ret 4`, entered at `esp` with `ebx` and `edx`
/// as its caller left them (`bl` and `dl` are rewritten; the rest reaches
/// `bba20` and `a9570`). Answers the registers retail returns with.
///
/// Writes the header's address over its argument slot (`E+4`) and reads it
/// back at the end. An inactive header (flags bit 1 clear) answers 0, an
/// attached one (bit 5) 1. Otherwise: clears header bit 2; wakes the root
/// (body `+c0` bit 2); the replicated transform (modes 4 and 5, body `+d8`
/// bit 0); the animation block's timers (`+12a` not none and the block's
/// `+68` not none); the type update, damage update and change colours; the
/// children; the component's step (`+b4` not none, `+c0` bit 6); then the
/// stun timer (`+b3`) counts down and answers 1, or with nothing changed
/// (`al` of every callee 0) header bit 1 is cleared unless bit 2 is set.
pub fn pre<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, edx: Option<u32>, object: u32) -> Boxed<'_, Scratch> {
    Box::pin(async move {
        let low = esp.wrapping_sub(PRE_FRAME);
        let scaled = (object & 0xffff).wrapping_mul(HEADER_BYTES);
        let array = h.read_u32(points::OBJECTS.base);
        let header = h.read_u32(array.wrapping_add(DATA)).wrapping_add(scaled);
        let flags = h.read_u8(header.wrapping_add(HEADER_FLAGS));
        let ebx = ebx & !0xff;
        h.write_u32(esp.wrapping_add(4), header);
        if flags & 2 == 0 {
            return Scratch { eax: low_byte(array, 0), ecx: Some(header), edx };
        }
        if flags & 0x20 != 0 {
            return Scratch { eax: low_byte(array, 1), ecx: Some(header), edx };
        }
        let cleared = flags & !4;
        let body = h.read_u32(header.wrapping_add(HEADER_BODY));
        h.write_u8(header.wrapping_add(HEADER_FLAGS), cleared);
        let bits = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 2;
        let mut s = Scratch { eax: low_byte(array, cleared), ecx: Some(header), edx: low_byte_of(edx, bits) };
        let mut esi = scaled;
        if bits & 1 != 0 {
            s.eax = object;
            let c = s.on(GuestCall::new(WAKE_FOR_POST)).ebx(ebx).esi(esi).edi(object);
            s = Scratch::after(h.call("object pre update wake bba20", low, c).await);
        }
        let globals = h.read_u32(points::GAME_GLOBALS.base);
        s.eax = h.read_u8(globals.wrapping_add(MODE)) as i8 as i32 as u32;
        if matches!(s.eax, 4 | 5) && h.read_u8(body.wrapping_add(REPLICATED)) & 1 != 0 {
            s.eax = object;
            let c = s.on(GuestCall::new(REPLICATED_TRANSFORM)).ebx(ebx).esi(esi).edi(object);
            s = Scratch::after(h.call("object pre update replicated transform a9570", low, c).await);
        }
        let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        let again = h.read_u32(data.wrapping_add(esi).wrapping_add(HEADER_BODY));
        s = Scratch { eax: NONE, ecx: Some(again), edx: Some(data) };
        let mut bl = 0u8;
        if h.read_u16(again.wrapping_add(ANIMATION)) != 0xffff {
            let offset = h.read_u16(body.wrapping_add(ANIMATION)) as i16 as i32 as u32;
            esi = body.wrapping_add(offset);
            let state = h.read_u32(esi.wrapping_add(ANIMATION_STATE));
            s.ecx = Some(state);
            if state != NONE {
                let c = s.on(GuestCall::new(ANIMATION_TICK)).ebx(ebx).esi(esi).edi(object);
                s = Scratch::after(h.call("object pre update animation tick 1cd4e0", low, c).await);
                bl = s.eax as u8;
            }
        }
        for (target, what) in [
            (TYPE_UPDATE, "object pre update type update 108c60"),
            (DAMAGE_UPDATE, "object pre update damage update d5de0"),
            (CHANGE_COLORS, "object pre update change colors be8e0"),
        ] {
            let c = s.on(GuestCall::new(target)).ebx(low_byte(ebx, bl)).esi(esi).edi(object).args([object]);
            s = Scratch::after(h.call(what, low, c).await);
            bl |= s.eax as u8;
        }
        esi = h.read_u32(body.wrapping_add(FIRST_CHILD));
        while esi != NONE {
            // `push esi; call bc470`: the child's argument and return address.
            let child_esp = low.wrapping_sub(8);
            h.write_u32(child_esp.wrapping_add(4), esi);
            s = pre(&mut *h, child_esp, low_byte(ebx, bl), s.edx, esi).await;
            bl |= s.eax as u8;
            let array = h.read_u32(points::OBJECTS.base);
            let data = h.read_u32(array.wrapping_add(DATA));
            let child_body = h.read_u32(data.wrapping_add((esi & 0xffff).wrapping_mul(HEADER_BYTES)).wrapping_add(HEADER_BODY));
            esi = h.read_u32(child_body.wrapping_add(NEXT_SIBLING));
            s = Scratch { eax: array, ecx: Some(data), edx: Some(child_body) };
        }
        let component = h.read_u32(body.wrapping_add(COMPONENT));
        s.eax = component;
        if component != NONE {
            let f = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 6;
            s.ecx = low_byte_of(s.ecx, f);
            if f & 1 != 0 {
                let components = h.read_u32(points::PHYSICS_COMPONENTS.base);
                let data = h.read_u32(components.wrapping_add(DATA));
                let record = (component & 0xffff).wrapping_mul(COMPONENT_BYTES).wrapping_add(data);
                s.eax = data;
                s.edx = Some(components);
                let c = s.on(GuestCall::new(COMPONENT_PRE_UPDATE)).ebx(low_byte(ebx, bl)).esi(esi).edi(record);
                s = Scratch::after(h.call("object pre update component 1ced00", low, c).await);
            }
        }
        let timer = h.read_u8(body.wrapping_add(TIMER));
        if timer != 0 {
            h.write_u8(body.wrapping_add(TIMER), timer - 1);
            return Scratch { eax: low_byte(s.eax, 1), ..s };
        }
        if bl == 0 {
            let header = h.read_u32(esp.wrapping_add(4));
            s.ecx = Some(header);
            let flags = h.read_u8(header.wrapping_add(HEADER_FLAGS));
            if flags & 4 == 0 {
                h.write_u8(header.wrapping_add(HEADER_FLAGS), flags & !2);
            }
        }
        Scratch { eax: low_byte(s.eax, bl), ..s }
    })
}

/// `bc820 (object)`; `ret 4`, entered at `esp` with the caller's `ebx`.
/// Answers the registers retail returns with (`eax` is `be1d0`'s).
///
/// With a physics component (`+b4`), its transform; then the node matrices,
/// or for a type 7 header (machine) with a component whose `+c0` bit 6 is
/// set and whose record's `+4` bit 15 is set, the component's nodes into
/// the node mask at `E-20`; the type post update (`108cd0`, as Rust);
/// `+c0` bit 1 takes bit 2 and bit 2 is cleared; the bounds; with header
/// bit 6 and the bounds' `al` 0, the attachments; the children; the notify.
pub fn post<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, object: u32) -> Boxed<'_, Scratch> {
    Box::pin(async move {
        let low = esp.wrapping_sub(POST_FRAME);
        let array = h.read_u32(points::OBJECTS.base);
        let data = h.read_u32(array.wrapping_add(DATA));
        let mut s = Scratch { eax: (object & 0xffff).wrapping_mul(3), ecx: Some(array), edx: Some(data) };
        let header = data.wrapping_add(s.eax.wrapping_mul(4));
        let body = h.read_u32(header.wrapping_add(HEADER_BODY));
        let mut edi = object;
        if h.read_u32(body.wrapping_add(COMPONENT)) != NONE {
            let c = s.on(GuestCall::new(COMPONENT_TRANSFORM)).ebx(ebx).esi(body).edi(edi).args([edi]);
            s = Scratch::after(h.call("object post update component transform bc5e0", low, c).await);
        }
        let kind = h.read_u8(header.wrapping_add(HEADER_KIND));
        s.ecx = low_byte_of(s.ecx, kind);
        s.eax = 1u32 << (kind & 31);
        if s.eax & 0x80 == 0 {
            let c = s.on(GuestCall::new(NODE_MATRICES)).ebx(ebx).esi(body).edi(edi).args([edi]);
            s = Scratch::after(h.call("object post update node matrices bd090", low, c).await);
        } else {
            let component = h.read_u32(body.wrapping_add(COMPONENT));
            s.eax = component;
            if component != NONE {
                let f = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 6;
                s.ecx = low_byte_of(s.ecx, f);
                if f & 1 != 0 {
                    let components = h.read_u32(points::PHYSICS_COMPONENTS.base);
                    s.edx = Some(components);
                    let record = h.read_u32(components.wrapping_add(DATA)).wrapping_add((component & 0xffff).wrapping_mul(COMPONENT_BYTES));
                    s.eax = h.read_u32(record.wrapping_add(COMPONENT_FLAGS)) >> 15;
                    if s.eax & 1 != 0 {
                        s = component_nodes(h, esp, body, record).await;
                    }
                    edi = h.read_u32(esp.wrapping_add(4));
                }
            }
        }
        s = type_post_update(&mut *h, low.wrapping_sub(4), ebx, edi).await;
        let old = h.read_u8(body.wrapping_add(PHYSICS_FLAGS));
        s.ecx = low_byte_of(s.ecx, old >> 2);
        let moved = (old & !2) | ((old & 4) >> 1);
        h.write_u8(body.wrapping_add(PHYSICS_FLAGS), moved & !4);
        let c = s.on(GuestCall::new(BOUNDS)).ebx(ebx).esi(body).edi(edi).args([edi]);
        s = Scratch::after(h.call("object post update bounds bdef0", low, c).await);
        if h.read_u8(header.wrapping_add(HEADER_FLAGS)) & 0x40 != 0 && s.eax as u8 == 0 {
            let c = s.on(GuestCall::new(ATTACHMENTS)).ebx(ebx).esi(body).edi(edi).args([edi, 1, 1, 0, 0]);
            s = Scratch::after(h.call("object post update attachments bef30", low, c).await);
        }
        let mut esi = h.read_u32(body.wrapping_add(FIRST_CHILD));
        while esi != NONE {
            // `push esi; call bc820`: the child's argument and return address.
            let child_esp = low.wrapping_sub(8);
            h.write_u32(child_esp.wrapping_add(4), esi);
            post(&mut *h, child_esp, ebx, esi).await;
            let array = h.read_u32(points::OBJECTS.base);
            let data = h.read_u32(array.wrapping_add(DATA));
            let child_body = h.read_u32(data.wrapping_add((esi & 0xffff).wrapping_mul(HEADER_BYTES)).wrapping_add(HEADER_BODY));
            esi = h.read_u32(child_body.wrapping_add(NEXT_SIBLING));
            s = Scratch { eax: array, ecx: Some(data), edx: Some(child_body) };
        }
        s.eax = edi;
        let c = s.on(GuestCall::new(NODES_NOTIFY)).ebx(ebx).esi(esi).edi(edi);
        Scratch::after(h.call("object post update nodes notify be1d0", low, c).await)
    })
}

/// `bc820`'s component branch: the node mask at `E-20` cleared for the
/// component's node count (body `+114` bytes, one bit per 52-byte record,
/// rounded up to dwords; `rep stosd`), then `1d3920(record, mask, 0)`.
async fn component_nodes<H: UpdateHost>(h: &mut H, esp: u32, body: u32, record: u32) -> Scratch {
    let bytes = h.read_u16(body.wrapping_add(NODE_BYTES)) as i16 as i32 as u32;
    let mut words = (bytes / NODE_RECORD).div_ceil(32);
    if words > POST_MASK / 4 {
        // Retail's `rep stosd` would run past the mask into its own frame.
        words = logging::gap!(
            POST_MASK / 4,
            "object post update: {words} mask dwords for {bytes:#x} node bytes (body {body:#x}) overrun the 8-dword mask; cleared 8"
        );
    }
    let mask = esp.wrapping_sub(POST_MASK);
    for i in 0..words {
        h.write_u32(mask.wrapping_add(4 * i), 0);
    }
    let c = GuestCall::new(COMPONENT_NODES)
        .eax(mask)
        .ecx(0)
        .edx(words * 4)
        .ebx(record)
        .esi(body)
        .edi(mask.wrapping_add(4 * words))
        .args([record, mask, 0]);
    Scratch::after(h.call("object post update component nodes 1d3920", esp.wrapping_sub(POST_COMPONENT_FRAME), c).await)
}

/// The descriptor of `object`'s type (`[468630 + 4 * (i8) body[+aa]]`),
/// and the objects' data pointer the lookup leaves in `edx`.
fn descriptor<H: UpdateHost>(h: &H, object: u32) -> (u32, u32) {
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(data.wrapping_add((object & 0xffff).wrapping_mul(HEADER_BYTES)).wrapping_add(HEADER_BODY));
    let kind = h.read_u8(body.wrapping_add(BODY_KIND)) as i8 as i32 as u32;
    (h.read_u32(DESCRIPTORS.wrapping_add(kind.wrapping_mul(4))), data)
}

/// `108cd0 (object: edi)`; `ret`, entered at `esp` with the caller's
/// `ebx`: slot `+44` of each level, called `(object)` with `ecx` the level,
/// `esi` the address of its entry. `eax` at return is the address of the
/// list's terminating entry, `ecx` 0.
pub async fn type_post_update<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, object: u32) -> Scratch {
    let (desc, data) = descriptor(h, object);
    let mut at = desc.wrapping_add(ANCESTRY);
    let mut level = h.read_u32(at);
    let mut edx = Some(data);
    let low = esp.wrapping_sub(TYPE_POST_FRAME);
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(POST_SLOT));
        if slot != 0 {
            let s = Scratch { eax: slot, ecx: Some(level), edx };
            let c = s.on(GuestCall::new(slot)).ebx(ebx).esi(at).edi(object).args([object]);
            h.call("object type post update slot", low, c).await;
            edx = None;
        }
        level = h.read_u32(at.wrapping_add(4));
        at = at.wrapping_add(4);
    }
    Scratch { eax: at, ecx: Some(0), edx }
}

/// The address of level `n`'s entry (`movsx edx, n16`), and `edx`.
fn level_at(desc: u32, n: u32) -> (u32, u32) {
    let edx = n as u16 as i16 as i32 as u32;
    (desc.wrapping_add(ANCESTRY).wrapping_add(edx.wrapping_mul(4)), edx)
}

/// `109050 (object: ebx, s0, s1, s2)`; `ret c`, entered at `esp`: slot
/// `+6c` of each level, called `(object, s0, s1, s2)` with `ecx` `s0` and
/// `edx` `s1` (read from the argument slots before each call), `esi` the
/// descriptor and `edi` the level's number. `eax` at return is the address
/// of the list's terminating entry.
pub async fn type_pose<H: UpdateHost>(h: &mut H, esp: u32, object: u32) -> Scratch {
    let (desc, data) = descriptor(h, object);
    let s2 = h.read_u32(esp.wrapping_add(0xc));
    let low = esp.wrapping_sub(DISPATCH_FRAME);
    let (mut at, mut edx) = (desc.wrapping_add(ANCESTRY), data);
    let mut level = h.read_u32(at);
    let mut n = 0u32;
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(POSE_SLOT));
        if slot != 0 {
            let s1 = h.read_u32(esp.wrapping_add(8));
            let s0 = h.read_u32(esp.wrapping_add(4));
            let c = GuestCall::new(slot).eax(slot).ecx(s0).edx(s1).ebx(object).esi(desc).edi(n).args([object, s0, s1, s2]);
            h.call("object type pose slot", low, c).await;
        }
        n = n.wrapping_add(1);
        (at, edx) = level_at(desc, n);
        level = h.read_u32(at);
    }
    Scratch { eax: at, ecx: Some(0), edx: Some(edx) }
}

/// `1090d0 (object: ebx, matrix)`; `ret 4`, entered at `esp`: slot `+70`
/// of each level, called `(object, matrix)` with `ecx` the level, `edx`
/// the objects' data at level 0 and the level's number after, `esi` the
/// number and `edi` the descriptor. `eax` at return is the address of the
/// list's terminating entry.
pub async fn type_after_root<H: UpdateHost>(h: &mut H, esp: u32, object: u32) -> Scratch {
    let (desc, data) = descriptor(h, object);
    let matrix = h.read_u32(esp.wrapping_add(4));
    let low = esp.wrapping_sub(DISPATCH_FRAME);
    let (mut at, mut edx) = (desc.wrapping_add(ANCESTRY), data);
    let mut level = h.read_u32(at);
    let mut n = 0u32;
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(AFTER_ROOT_SLOT));
        if slot != 0 {
            let c = GuestCall::new(slot).eax(slot).ecx(level).edx(edx).ebx(object).esi(n).edi(desc).args([object, matrix]);
            h.call("object type after root slot", low, c).await;
        }
        n = n.wrapping_add(1);
        (at, edx) = level_at(desc, n);
        level = h.read_u32(at);
    }
    Scratch { eax: at, ecx: Some(0), edx: Some(edx) }
}
