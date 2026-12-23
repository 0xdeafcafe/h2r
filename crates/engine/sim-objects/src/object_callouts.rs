//! The walks' callouts `a9570`, `108a90`, `fd910`, `bf380`, `bf240` and `bb050` as
//! typed kernels over a [`Callout`] host (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Walk callouts"), read at their addresses in the retail image. Each
//! keeps its callees as guest calls, made where retail makes them: `E` is
//! the entry `ESP`, and each call reserves the bytes retail pushed below
//! `E` before it, so the callee's `ESP` is retail's. The frame words a
//! callee reads through a pointer (the record, the iterator, the done
//! bytes, the cluster array, the reference slots) are written where retail
//! keeps them. Each call sets the registers retail wrote since the last
//! call that the callee may read; the rest hold what the last guest code
//! left, as in retail.
//!
//! | Kernel | Retail | Frame below `E` | Guest calls |
//! |---|---|---|---|
//! | [`replicated_transform`] | `(object: eax)`; `ret` | `28`, then `esi`, `edi`, `ebx` | `a9640`, `a9820`, `a9a70`, `a9b40`, `a99f0` |
//! | [`type_new`] | `(object: ebx, a, b) -> al`; `ret 8` | `ebp`, `esi`, `edi` | each ancestor's slot `+2c` |
//! | [`deferred_fire`] | `()`; `ret` | `14` | `baeb0`, `fd980` |
//! | [`collect`] | `()`; `ret` | `2a04` (`_chkstk`), then `ebx`, `ebp`, `esi`, `edi` | each pass's `pre` and `main` |
//! | [`collect_gate`] | `(mode: eax, done: esi) -> al`; `ret` | `edi` (mode 3) | none |
//! | [`collect_gather`] | `(mode, scratch, size)`; `ret c` | none | none |
//! | [`spatial_visit`] | `(lists, types, location, centre, radius, out, capacity) -> ax`; `ret 1c` | `420`, then `ebx`, `ebp`, `esi`, `edi` | `14a5b0`, `b8940`, `b8a10` |
//!
//! Each returns the `eax` retail leaves; the callers read `al` or `ax`.
//! [`collect`] runs [`collect_gate`] as Rust, and the three collector
//! kernels take their sizes and thresholds from an [`ObjectLimits`] ([`crate::limits::LIMITS`] in
//! play). [`collect`] counts its modes, its gate's no answers and its
//! passes in [`collect_counts`], from the last map load.

use guest_layout::{Datum, DatumArray};
use guest_layout::entry::GuestCall;
use guest_layout::points;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::limits::ObjectLimits;
use crate::mark_walks::{Reference, object_body};
use crate::marks::{self, Marks};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::weapon::part::WeaponPart;

const NONE: u32 = u32::MAX;

/// `a9640 (edi object)`; `ret`.
pub const REPLICATED_ATTACHED: u32 = points::OBJECT_REPLICATED_ATTACHED.base;
/// `a9820 (ecx object; record)`; `ret 4`.
pub const REPLICATED_READ: u32 = points::OBJECT_REPLICATED_READ.base;
/// `a9a70 (eax object, edx record)`; `ret`.
pub const REPLICATED_POSITION: u32 = points::OBJECT_REPLICATED_POSITION.base;
/// `a9b40 (eax object; record)`; `ret 4`.
pub const REPLICATED_MOTION: u32 = points::OBJECT_REPLICATED_MOTION.base;
/// `a99f0 (eax object; record)`; `ret 4`.
pub const REPLICATED_REPORT: u32 = points::OBJECT_REPLICATED_REPORT.base;
/// `baeb0 (iterator) -> eax`; `ret 4`.
pub const ITERATOR_NEXT: u32 = points::OBJECT_ITERATOR_NEXT.base;
/// `fd980 (weapon)`; `ret 4`.
pub const DEFERRED_FIRE_ONE: u32 = points::WEAPON_DEFERRED_FIRE_ONE.base;
/// `bf1c0 (eax mode, esi done) -> al`; `ret`: [`collect_gate`], no guest
/// call.
pub const COLLECT_GATE: u32 = points::OBJECTS_COLLECT_GATE.base;
/// `bf240 (mode, scratch, size)`; `ret c`: [`collect_gather`], no guest
/// call. The second pass's `pre` in [`COLLECT_TABLE`].
pub const COLLECT_GATHER: u32 = points::OBJECTS_COLLECT_GATHER.base;
/// The game globals: byte `+c` is 4 on a client.
pub const GAME_GLOBALS: u32 = guest_layout::global::GAME_GLOBALS.base;
/// `14a5b0 (cluster, centre, radius, capacity, out) -> ax`; `ret 14`.
pub const CLUSTER_FLOOD: u32 = points::COLLISION_CLUSTER_FLOOD.base;
/// `b8940 (ebx next; cluster, bounds) -> eax`; `ret 8`.
pub const CLUSTER_FIRST_COLLIDEABLE: u32 = points::OBJECT_CLUSTER_FIRST_COLLIDEABLE.base;
/// `b8a10 (ebx next; cluster, bounds) -> eax`; `ret 8`.
pub const CLUSTER_FIRST_OTHER: u32 = points::OBJECT_CLUSTER_FIRST_OTHER.base;

/// Every fixed guest function the kernels call. The type slots and the
/// collector's passes are called at addresses read from their tables.
pub const GUEST_CALLS: [u32; 10] = [
    REPLICATED_ATTACHED,
    REPLICATED_READ,
    REPLICATED_POSITION,
    REPLICATED_MOTION,
    REPLICATED_REPORT,
    ITERATOR_NEXT,
    DEFERRED_FIRE_ONE,
    CLUSTER_FLOOD,
    CLUSTER_FIRST_COLLIDEABLE,
    CLUSTER_FIRST_OTHER,
];

/// The type descriptors, by object type.
pub const DESCRIPTORS: u32 = 0x0046_8630;
/// The collector's passes: `{ types, gated, pre, main }`, 16 bytes each,
/// ended by a zero `main`; retail's `edi` points at `pre`.
pub const COLLECT_TABLE: u32 = 0x0044_0578;
/// The phase state: `+1` a collection asked, `+2` a full one, `+4` a word.
pub const PHASE_STATE: u32 = 0x004d_e2f4;
/// The object memory heap's state: `+28`, `+2c`, `+38`.
pub const HEAP_STATE: u32 = 0x004d_e2ec;
/// The return address the stack probe `320560` leaves at `E-4`.
const COLLECT_PROBE_RETURN: u32 = 0x000b_f38a;
/// The return address `bf380`'s call of `bf1c0` (at `0xbf444`) leaves at
/// `S-4`.
const COLLECT_GATE_RETURN: u32 = 0x000b_f449;
/// `bf380` ends, in no mode, while the phase state's word `+4` is below
/// this (`cmp word [eax+4], 0x32` at `0xbf3fa`). Not a share of the pool.
const COLLECT_WORD_FLOOR: i16 = 0x32;
/// `bf1c0` in mode 2 answers another pass while the word is above this
/// (`cmp word [eax+4], 0x1e` at `0xbf22d`, `setg`). Not a share of the
/// pool.
const GATE_WORD_FLOOR: i16 = 0x1e;
/// `[0x45dbd8]`: `0.0`, the radius the visit floods above.
pub const ZERO: u32 = 0x0045_dbd8;
/// The visit's active byte, generation and retail's per-slot marks; the
/// kernel takes each mark's address from its [`Marks`].
pub const VISIT_ACTIVE: u32 = Marks::RETAIL.active;
pub const VISIT_GENERATION: u32 = Marks::RETAIL.generation;
pub const VISIT_MARKS: u32 = Marks::RETAIL.base;
/// The flood's active byte and epoch.
pub const FLOOD_ACTIVE: u32 = 0x004e_7411;
pub const FLOOD_EPOCH: u32 = 0x004e_7414;
/// The reference arrays of the two lists: `+24` the element size, `+44`
/// the data.
pub const LIST_COLLIDEABLE: u32 = 0x004d_e2e4;
pub const LIST_OTHER: u32 = 0x004d_e2d8;

/// `a9570`'s frame below `E` at `a9640`: `sub esp, 28`, `esi`, `edi`.
pub const REPLICATED_FRAME: u32 = 0x30;
/// At the other four calls: and `ebx`.
pub const REPLICATED_RECORD_FRAME: u32 = 0x34;
/// `108a90`'s at its slot calls: `ebp`, `esi`, `edi`.
pub const TYPE_NEW_FRAME: u32 = 0xc;
/// `fd910`'s: `sub esp, 14`.
pub const DEFERRED_FRAME: u32 = 0x14;
/// `bf380`'s at retail's limits: the probe's `2a04`, `ebx`, `ebp`, `esi`,
/// `edi`. Its `S` is `E - limits.collect_frame()`, this at
/// [`ObjectLimits::RETAIL`].
pub const COLLECT_FRAME: u32 = ObjectLimits::RETAIL.collect_frame();
/// `bb050`'s: `sub esp, 420`, `ebx`, `ebp`, `esi`, `edi`. Its `S` is
/// `E - VISIT_FRAME`.
pub const VISIT_FRAME: u32 = 0x430;

fn low(v: u32, byte: u32) -> u32 {
    (v & !0xff) | (byte & 0xff)
}

fn i16_of(v: u32) -> i16 {
    v as u16 as i16
}

/// `movsx r32, r16`.
fn sx16(v: u32) -> u32 {
    i16_of(v) as i32 as u32
}

guest_layout::layout! {
    /// The record `a9820` fills in [`replicated_transform`]'s frame.
    pub struct ReplicatedRecord: 0x28 {
        /// Bit 0 the position is replicated, bit 1 the motion.
        FLAGS flags @ 0x00: u8,
        /// The same word, read after the report: nonzero ends the kernel
        /// with it.
        FIRST first @ 0x00: u32,
    }
}

guest_layout::layout! {
    /// The object iterator [`deferred_fire`] sets up at `E-10`.
    pub struct ObjectIterator: 0x10 {
        /// The object types it walks, as a bit mask: 4.
        TYPES types @ 0x00: u32,
        /// Set to 2 before the first step; the stepper reads it.
        START start @ 0x04: u8,
        /// Set to 0 before the first step.
        SKIP skip @ 0x06: u16,
        /// The object it is at, none before the first step.
        HANDLE handle @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// [`deferred_fire`]'s frame (`S`, `E - 14`).
    pub struct DeferredFrame: 0x14 {
        /// The body the iterator last answered.
        BODY body @ 0x00: u32,
        /// The iterator (`E-10`).
        ITERATOR iterator @ 0x04: [u32; 4],
        /// The stack guard word retail fills below `E`.
        GUARD guard @ 0x10: u32,
    }
}

guest_layout::layout! {
    /// A type's descriptor, in [`DESCRIPTORS`].
    pub struct TypeDescriptor: 0x88 {
        /// The type's `new` slot: a guest function `(object, a, b)`, none
        /// for no work.
        NEW new @ 0x2c: u32,
        /// The type's ancestry: descriptors, from the base type down, a
        /// zero ending the list.
        ANCESTRY ancestry @ 0x84: u32,
    }
}

guest_layout::layout! {
    /// The collector's phase state ([`PHASE_STATE`]).
    pub struct PhaseState: 0x0c {
        /// A collection was asked.
        ASKED asked @ 0x01: u8,
        /// The asked collection is a full one.
        FULL full @ 0x02: u8,
        /// A count the collector's modes and gate compare to a floor.
        WORD word @ 0x04: i16,
        /// The first root object, linked through its [`ObjectCore::NEXT_ROOT`].
        ROOTS roots @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// The object memory heap ([`HEAP_STATE`]).
    pub struct HeapState: 0x3c {
        /// Subtracted from the top's first word to count what is handed out.
        USED_FROM used_from @ 0x28: u32,
        /// The heap's size in bytes.
        CAPACITY capacity @ 0x2c: u32,
        /// The top block, none (0) when nothing is handed out.
        TOP top @ 0x38: u32,
    }
}

guest_layout::layout! {
    /// The game globals' byte the collector reads.
    pub struct GameGlobals: 0x10 {
        /// The role this machine plays: 4 on a client.
        ROLE role @ 0x0c: u8,
    }
}

/// [`GameGlobals::ROLE`] on a client.
pub(crate) const CLIENT: u8 = 4;

guest_layout::layout! {
    /// [`collect`]'s frame (`S`); its scratch follows the buffer.
    pub struct CollectFrame: 0x214 {
        /// The pass's done byte: set to repeat the pass.
        PASS_DONE pass_done @ 0x12: u8,
        /// The gate's done byte: set to let the gated passes run.
        DONE done @ 0x13: u8,
        /// The buffer a pass's `main` fills (`0x200` bytes).
        BUFFER buffer @ 0x14: u32,
    }
}

/// Where the scratch sits in [`CollectFrame`], past the buffer.
const COLLECT_SCRATCH: u32 = 0x214;
/// The buffer's size, handed to a pass's `main`.
const COLLECT_BUFFER: u32 = 0x200;

guest_layout::layout! {
    /// One pass of the collector's table ([`COLLECT_TABLE`]).
    pub struct CollectPass: 0x10 {
        /// The modes the pass runs in, one bit each.
        TYPES types @ 0x00: u32,
        /// The pass runs only once the gate's done byte is set.
        GATED gated @ 0x04: u8,
        /// Run once before the pass's `main`; none for none.
        PRE pre @ 0x08: u32,
        /// Run until it clears the pass's done byte; zero ends the table.
        MAIN main @ 0x0c: u32,
    }
}

guest_layout::layout! {
    /// [`collect_gather`]'s scratch: the roots with no parent.
    pub struct Gathered: 0x04 {
        /// How many handles follow.
        COUNT count @ 0x00: u32,
        /// The first handle; the rest follow it, four bytes each.
        HANDLES handles @ 0x04: u32,
    }
}

/// `a9570 (object: eax)`; `ret`. `E-28` is a 40-byte record. Nothing unless
/// body `+d8` bit 0 is set (`eax` is the header index times 3 then). An
/// attached object (`+14` not none) goes to `a9640`. Otherwise the record
/// is zeroed and filled by `a9820(record)`; record bit 0 runs `a9a70`,
/// bit 1 `a9b40(record)`, and either runs `a99f0(record)`, whose zero first
/// record word, or neither bit, clears `+d8` bit 0. `ebx` is the entry's.
pub async fn replicated_transform<H: Callout>(h: &mut H, entry: u32, ebx: u32, object: u32) -> u32 {
    let body = h.body(Datum(object));
    if h.field(body, ObjectCore::REPLICATION) & 1 == 0 {
        return (object & 0xffff) * 3;
    }
    if h.field(body, ObjectCore::PARENT).0 != NONE {
        let c = GuestCall::new(REPLICATED_ATTACHED).edi(object).reserve(REPLICATED_FRAME);
        return h.call("replicated transform attached a9640", c).await.eax;
    }
    let record = entry.wrapping_sub(ReplicatedRecord::SIZE);
    for k in 0..ReplicatedRecord::SIZE / 4 {
        h.write_u32(record.wrapping_add(4 * k), 0);
    }
    let read = GuestCall::new(REPLICATED_READ)
        .ecx(object)
        .ebx(low(ebx, 0))
        .esi(body)
        .args([record])
        .reserve(REPLICATED_RECORD_FRAME);
    let mut eax = h.call("replicated transform read a9820", read).await.eax;
    let mut ran = false;
    if h.field(record, ReplicatedRecord::FLAGS) & 1 != 0 {
        let c = GuestCall::new(REPLICATED_POSITION).eax(object).edx(record).reserve(REPLICATED_RECORD_FRAME);
        h.call("replicated transform position a9a70", c).await;
        ran = true;
    }
    let mut report = ran;
    if h.field(record, ReplicatedRecord::FLAGS) & 2 != 0 {
        let c = GuestCall::new(REPLICATED_MOTION).eax(object).edx(record).args([record]).reserve(REPLICATED_RECORD_FRAME);
        h.call("replicated transform motion a9b40", c).await;
        report = true;
    }
    if report {
        let c = GuestCall::new(REPLICATED_REPORT)
            .eax(object)
            .ebx(low(ebx, u32::from(ran)))
            .esi(body)
            .args([record])
            .reserve(REPLICATED_RECORD_FRAME);
        h.call("replicated transform report a99f0", c).await;
        eax = h.field(record, ReplicatedRecord::FIRST);
        if eax != 0 {
            return eax;
        }
    }
    let flags = h.field(body, ObjectCore::REPLICATION);
    h.set_field(body, ObjectCore::REPLICATION, flags & 0xfe);
    eax
}

/// `108a90 (object: ebx, a, b) -> al`; `ret 8`. The object's descriptor
/// (`movsx` of body `+aa`) lists its ancestry at `+84`, zero ended; each
/// type's slot `+2c`, while `al` is still 1, is called `(object, a, b)`
/// (`ret c`) and its `al` kept. `al` starts 1 over the body's address;
/// `ebp` is `b` at each call (a register no guest call sets).
pub async fn type_new<H: Callout>(h: &mut H, object: u32, a: u32, b: u32) -> u32 {
    let body = h.body(Datum(object));
    let kind = h.field(body, ObjectCore::BODY_KIND) as i8 as i32 as u32;
    let descriptor = h.read_u32(kind.wrapping_mul(4).wrapping_add(DESCRIPTORS));
    let mut eax = low(body, 1);
    let mut at = descriptor.wrapping_add(TypeDescriptor::ANCESTRY.offset);
    if h.read_u32(at) == 0 {
        return eax;
    }
    let mut index: u32 = 0;
    loop {
        let slot = h.field(h.read_u32(at), TypeDescriptor::NEW);
        if slot != 0 {
            if eax & 0xff != 0 {
                let c = GuestCall::new(slot)
                    .eax(eax)
                    .ecx(slot)
                    .edx(a)
                    .ebx(object)
                    .esi(descriptor)
                    .edi(index)
                    .args([object, a, b])
                    .reserve(TYPE_NEW_FRAME);
                let r = h.call("type new slot +2c", c).await.eax;
                eax = low(r, u32::from(r & 0xff != 0));
            } else {
                eax = low(eax, 0);
            }
        }
        index = index.wrapping_add(1);
        at = descriptor.wrapping_add(sx16(index).wrapping_mul(4)).wrapping_add(TypeDescriptor::ANCESTRY.offset);
        if h.read_u32(at) == 0 {
            return eax;
        }
    }
}

/// `fd910`; `ret`. An object iterator at `E-10` (`+0` types 4, byte `+4`
/// 2, word `+6` 0, `+8` the current handle, none at first; `E-4`
/// `86868686`) stepped by `baeb0(iterator)`; the body it answers goes to
/// `E-14`, and a weapon whose body `+16c` bit 0 is set goes to
/// `fd980(handle)`. `eax` is 0 at the end.
pub async fn deferred_fire<H: Callout>(h: &mut H, entry: u32) -> u32 {
    let frame = entry.wrapping_sub(DeferredFrame::SIZE);
    let iterator = DeferredFrame::ITERATOR.at(frame);
    h.set_field(frame, DeferredFrame::GUARD, 0x8686_8686);
    h.set_field(iterator, ObjectIterator::TYPES, 4);
    h.set_field(iterator, ObjectIterator::START, 2);
    h.set_field(iterator, ObjectIterator::SKIP, 0);
    h.set_field(iterator, ObjectIterator::HANDLE, NONE);
    let mut next = GuestCall::new(ITERATOR_NEXT).eax(iterator).args([iterator]).reserve(DEFERRED_FRAME);
    loop {
        let body = h.call("deferred fire next baeb0", next).await.eax;
        h.set_field(frame, DeferredFrame::BODY, body);
        if body == 0 {
            return 0;
        }
        if h.field(kind_part(body), WeaponPart::FIRED_FLAGS) & 1 != 0 {
            let handle = h.field(iterator, ObjectIterator::HANDLE);
            let c = GuestCall::new(DEFERRED_FIRE_ONE).eax(body).ecx(handle).args([handle]).reserve(DEFERRED_FRAME);
            h.call("deferred fire fd980", c).await;
        }
        next = GuestCall::new(ITERATOR_NEXT).edx(iterator).args([iterator]).reserve(DEFERRED_FRAME);
    }
}

/// `bf380`; `ret`. `S = E - limits.collect_frame()` (retail `2a14`): the
/// done bytes `S+12` (a pass's) and `S+13` (the gate's), the buffer `S+14`
/// (`200`), the scratch `S+214` (`limits.collect_scratch`, retail `2800`,
/// up to `E`). The stack probe leaves its return address at `E-4` and the
/// entry `ecx` at `E-8`; it is no guest call here.
///
/// The mode: with phase state `+1` set, 1 when `+2` is clear, else 0;
/// otherwise 3 when the heap's free space ([`heap_free`]) is at most
/// `limits.collect_heap_free` (retail `cccc`) or at most
/// `limits.collect_slots_free` (`66`) of `limits.slots` (`800`) are free
/// (less `[objects+3c]`, the active count), none (the end) when the
/// state's word `+4` is below `32`, else 2. Then the passes from `440578`
/// while [`collect_gate`] (`bf1c0`, run as Rust over the same `limits`)
/// answers yes: a pass whose type bits hold the mode (and, gated, only
/// with the gate's done byte set) calls `pre(mode, scratch, size)` once
/// (`ret c`) and `main(mode, scratch, size, S+12, buffer, 200)` (`ret
/// 18`), `size` the scratch's; a set `S+12` repeats the pass. The phase
/// state's `+1` and `+2` are cleared at every end. `ebx`, `ecx` are the entry's.
pub async fn collect<H: Callout>(h: &mut H, limits: &ObjectLimits, entry: u32, ebx: u32, ecx: u32) -> u32 {
    h.write_u32(entry.wrapping_sub(4), COLLECT_PROBE_RETURN);
    h.write_u32(entry.wrapping_sub(8), ecx);
    let frame = limits.collect_frame();
    let s = entry.wrapping_sub(frame);
    let state = h.read_u32(PHASE_STATE);
    let mode;
    if h.field(state, PhaseState::ASKED) != 0 {
        let full = h.field(state, PhaseState::FULL);
        mode = u32::from(full == 0);
        collect_counts::note(if mode == 1 { &collect_counts::MODE_1 } else { &collect_counts::MODE_0 });
    } else if heap_free(h) as i32 <= limits.collect_heap_free as i32 {
        mode = 3;
        collect_counts::note(&collect_counts::MODE_3_HEAP);
    } else {
        let objects = h.read_u32(points::OBJECTS.base);
        let active = h.field(objects, DatumArray::ACTIVE_COUNT) as u32;
        if limits.slots.wrapping_sub(active) as i32 <= limits.collect_slots_free as i32 {
            mode = 3;
            collect_counts::note(&collect_counts::MODE_3_SLOTS);
        } else if h.field(state, PhaseState::WORD) < COLLECT_WORD_FLOOR {
            collect_counts::note(&collect_counts::IDLE);
            clear_asked(h, state);
            return objects;
        } else {
            mode = 2;
            collect_counts::note(&collect_counts::MODE_2);
        }
    }
    let done = CollectFrame::DONE.at(s);
    let pass_done = CollectFrame::PASS_DONE.at(s);
    let buffer = CollectFrame::BUFFER.at(s);
    let scratch = s.wrapping_add(COLLECT_SCRATCH);
    h.write_u8(done, 0);
    let mut pre_ran = false;
    let mut row = COLLECT_TABLE.wrapping_sub(CollectPass::PRE.offset);
    loop {
        if h.field(row, CollectPass::MAIN) == 0 {
            let state = h.read_u32(PHASE_STATE);
            clear_asked(h, state);
            return 0;
        }
        // `call bf1c0` at `0xbf444`, with `edi` the pass.
        let gate = s.wrapping_sub(4);
        h.write_u32(gate, COLLECT_GATE_RETURN);
        if collect_gate(h, limits, gate, mode, done, CollectPass::PRE.at(row)) & 0xff == 0 {
            collect_counts::note(&collect_counts::GATE_NO);
            let state = h.read_u32(PHASE_STATE);
            clear_asked(h, state);
            return state;
        }
        let bit = 1u32 << (mode & 31);
        let runs = h.field(row, CollectPass::TYPES) & bit != 0 && (h.field(row, CollectPass::GATED) == 0 || h.read_u8(done) != 0);
        if runs {
            if !pre_ran {
                let pre = h.field(row, CollectPass::PRE);
                if pre != 0 {
                    let c = GuestCall::new(pre)
                        .eax(pre)
                        .ecx(scratch)
                        .edx(bit)
                        .ebx(low(ebx, 0))
                        .esi(done)
                        .edi(CollectPass::PRE.at(row))
                        .args([mode, scratch, limits.collect_scratch])
                        .reserve(frame);
                    h.call("collect pass pre", c).await;
                }
                pre_ran = true;
            }
            h.write_u8(pass_done, 0);
            collect_counts::note(&collect_counts::PASSES);
            let main = h.field(row, CollectPass::MAIN);
            let c = GuestCall::new(main)
                .eax(pass_done)
                .ecx(scratch)
                .edx(buffer)
                .ebx(low(ebx, 1))
                .esi(done)
                .edi(CollectPass::PRE.at(row))
                .args([mode, scratch, limits.collect_scratch, pass_done, buffer, COLLECT_BUFFER])
                .reserve(frame);
            h.call("collect pass main", c).await;
            if h.read_u8(pass_done) != 0 {
                continue;
            }
        }
        row = row.wrapping_add(CollectPass::SIZE);
        pre_ran = false;
    }
}

/// What [`collect`] did since the last map load: the mode each run picked
/// (mode 3 split by the trigger that picked it), the runs that ended in no
/// mode, the gate's no answers that ended a run, and the passes' `main`
/// calls. Plain counters for the agent API's `sim.pools`
/// (docs/extensions/agent/agent-api-world.md, "`sim.pools`"); the
/// map-load observer in `sim_bridge::sim_objects` calls [`reset`](collect_counts::reset).
pub mod collect_counts {
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Phase state `+1` set with `+2` set: mode 0.
    pub static MODE_0: AtomicU64 = AtomicU64::new(0);
    /// Phase state `+1` set with `+2` clear: mode 1.
    pub static MODE_1: AtomicU64 = AtomicU64::new(0);
    /// The phase state's word `+4` at `32` or above: mode 2.
    pub static MODE_2: AtomicU64 = AtomicU64::new(0);
    /// Mode 3 for the heap: free bytes at most `collect_heap_free`.
    pub static MODE_3_HEAP: AtomicU64 = AtomicU64::new(0);
    /// Mode 3 for the slots: free slots at most `collect_slots_free`
    /// (the heap had room).
    pub static MODE_3_SLOTS: AtomicU64 = AtomicU64::new(0);
    /// No mode: the run ended at once.
    pub static IDLE: AtomicU64 = AtomicU64::new(0);
    /// [`super::collect_gate`] answered no and ended the run.
    pub static GATE_NO: AtomicU64 = AtomicU64::new(0);
    /// A pass's `main` was called.
    pub static PASSES: AtomicU64 = AtomicU64::new(0);

    const ALL: [&AtomicU64; 8] = [&MODE_0, &MODE_1, &MODE_2, &MODE_3_HEAP, &MODE_3_SLOTS, &IDLE, &GATE_NO, &PASSES];

    /// The counts at one read.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Counts {
        pub mode_0: u64,
        pub mode_1: u64,
        pub mode_2: u64,
        pub mode_3_heap: u64,
        pub mode_3_slots: u64,
        pub idle: u64,
        pub gate_no: u64,
        pub passes: u64,
    }

    pub(super) fn note(c: &AtomicU64) {
        c.fetch_add(1, Ordering::Relaxed);
    }

    /// Every count.
    pub fn read() -> Counts {
        let r = |c: &AtomicU64| c.load(Ordering::Relaxed);
        Counts {
            mode_0: r(&MODE_0),
            mode_1: r(&MODE_1),
            mode_2: r(&MODE_2),
            mode_3_heap: r(&MODE_3_HEAP),
            mode_3_slots: r(&MODE_3_SLOTS),
            idle: r(&IDLE),
            gate_no: r(&GATE_NO),
            passes: r(&PASSES),
        }
    }

    /// Every count back to 0: a map load.
    pub fn reset() {
        for c in ALL {
            c.store(0, Ordering::Relaxed);
        }
    }
}

/// The object heap's free bytes, as `bf380` and `bf1c0` read them: its
/// size `+2c` less what is handed out, `[+38] - +28 + +38` (none when
/// `+38` is 0).
fn heap_free<H: GuestMem>(h: &H) -> u32 {
    let heap = h.read_u32(HEAP_STATE);
    let top = h.field(heap, HeapState::TOP);
    let used = if top != 0 {
        h.read_u32(top).wrapping_sub(h.field(heap, HeapState::USED_FROM)).wrapping_add(top)
    } else {
        0
    };
    h.field(heap, HeapState::CAPACITY).wrapping_sub(used)
}

/// `bf1c0 (mode: eax, done: esi) -> al`; `ret`: whether the collector
/// runs another pass in `mode`, and the done byte at `done` (written in
/// every mode) that lets its gated passes run. `entry` is the gate's
/// `ESP` (its return address); `edi` the entry's, which mode 3 pushes at
/// `entry-4`. Signed compares throughout.
///
/// | Mode | Answer (`al`) | Done byte | `eax` above `al` |
/// |---|---|---|---|
/// | 1 or below | 1 | 0 | the mode's |
/// | 2 | the phase state's word `+4` above `1e` | 0 | `[0x4de2f4]` |
/// | 3 and above | heap free below `limits.pass_heap_free` (`19999`), or slots above the high water (`[objects+20] - [objects+38]`) below `limits.pass_slots_free` (`cc`) | heap free below `limits.gated_heap_free` (`6666`), or those slots below `limits.gated_slots_free` (`33`) | `[0x4e0300]` |
///
/// The slot count is the array header's maximum (`+20`), as retail reads
/// it; the thresholds are the limits'. Retail's `ecx` and `edx` leftovers
/// are not kept: its one caller, `bf380` ([`collect`]), reads only `al`.
pub fn collect_gate<H: GuestMem>(h: &mut H, limits: &ObjectLimits, entry: u32, mode: u32, done: u32, edi: u32) -> u32 {
    if mode as i32 <= 1 {
        h.write_u8(done, 0);
        return low(mode, 1);
    }
    if mode == 2 {
        let state = h.read_u32(PHASE_STATE);
        let more = h.field(state, PhaseState::WORD) > GATE_WORD_FLOOR;
        h.write_u8(done, 0);
        return low(state, more.into());
    }
    let free = heap_free(h) as i32;
    h.write_u32(entry.wrapping_sub(4), edi);
    let objects = h.read_u32(points::OBJECTS.base);
    let high = h.field(objects, DatumArray::HIGH_WATER) as u32;
    let slots = (h.field(objects, DatumArray::MAXIMUM_COUNT) as u32).wrapping_sub(high) as i32;
    let more = free < limits.pass_heap_free as i32 || slots < limits.pass_slots_free as i32;
    let gated = free < limits.gated_heap_free as i32 || slots < limits.gated_slots_free as i32;
    h.write_u8(done, gated.into());
    low(objects, more.into())
}

/// `bf240 (mode, scratch, size)`; `ret c`: the collector's root pass `pre`
/// (the pass of types `f`, whose `main` `bf2c0` takes one handle from the
/// end of the list each call and deletes it). It walks the root objects,
/// the phase state's list at `+8` linked through body `+1c`, and appends
/// each object with no parent (body `+14` none) to `scratch`: `[scratch]`
/// the count (zeroed first), `[scratch + 4 + 4i]` the handles. On a client
/// (the game globals' byte `+c` is 4) an object with a `+d4` is left out.
/// The walk ends at the list's end or once the count reaches
/// `limits.slots` (retail's `cmp edi, 0x800` at `0xbf272`, `jae`), so at
/// most one handle per slot; [`collect`] sizes the scratch from the same
/// limits ([`ObjectLimits::collect_scratch`]). `mode` and `size` are
/// unread, as in retail. Retail's `eax`: `[0x4de2f4]` for an empty list,
/// else the last body read.
pub fn collect_gather<H: GuestMem>(h: &mut H, limits: &ObjectLimits, scratch: u32) -> u32 {
    let state = h.read_u32(PHASE_STATE);
    h.set_field(scratch, Gathered::COUNT, 0);
    let mut next = h.field(state, PhaseState::ROOTS);
    if next == NONE {
        return state;
    }
    let globals = h.read_u32(GAME_GLOBALS);
    let objects = h.read_u32(points::OBJECTS.base);
    let mut eax = state;
    loop {
        let count = h.field(scratch, Gathered::COUNT);
        if count >= limits.slots {
            return eax;
        }
        let data = h.field(objects, DatumArray::DATA);
        let body = object_body(h, data, next);
        eax = body;
        let client_owned = h.field(globals, GameGlobals::ROLE) == CLIENT && h.field(body, ObjectCore::ENTITY) != NONE;
        if !client_owned && h.field(body, ObjectCore::PARENT).0 == NONE {
            h.write_u32(Gathered::HANDLES.at(scratch).wrapping_add(count.wrapping_mul(4)), next);
            let n = h.field(scratch, Gathered::COUNT);
            h.set_field(scratch, Gathered::COUNT, n.wrapping_add(1));
        }
        next = h.field(body, ObjectCore::NEXT_ROOT).0;
        if next == NONE {
            return eax;
        }
    }
}

fn clear_asked<H: GuestMem>(h: &mut H, state: u32) {
    h.set_field(state, PhaseState::ASKED, 0);
    h.set_field(state, PhaseState::FULL, 0);
}

/// One reference list's walk in [`spatial_visit`].
struct List {
    /// The list's reference array pointer.
    array: u32,
    /// The frame slot holding the next reference.
    next: u32,
    /// Retail's order of the subtractions and sums for this list.
    collideable: bool,
}

/// What a visit is asked.
struct Query {
    marks: Marks,
    types: u32,
    centre: u32,
    radius: u32,
    out: u32,
    capacity: i16,
}

guest_layout::layout! {
    /// [`spatial_visit`]'s stack arguments, above the return address at `E`.
    pub struct VisitArgs: 0x20 {
        /// Bit 0 the collideable list, bit 1 the other; zero becomes none.
        LISTS lists @ 0x04: u32,
        /// The object types to visit, one bit each; zero becomes none.
        TYPES types @ 0x08: u32,
        /// The location record: its word at `+4` is the cluster.
        LOCATION location @ 0x0c: u32,
        /// The centre of the query sphere.
        CENTRE centre @ 0x10: u32,
        /// The radius of the query sphere.
        RADIUS radius @ 0x14: u32,
        /// The objects found, one handle each.
        OUT out @ 0x18: u32,
        /// How many objects `out` takes.
        CAPACITY capacity @ 0x1c: u16,
    }
}

guest_layout::layout! {
    /// A location record.
    pub struct Location: 0x08 {
        /// The structure cluster, none `ffff`.
        CLUSTER cluster @ 0x04: u16,
    }
}

guest_layout::layout! {
    /// [`spatial_visit`]'s frame (`S`, `E - 430`), up to the cluster list.
    pub struct VisitFrame: 0x30 {
        /// How many objects have been found.
        COUNT count @ 0x10: u32,
        /// How many clusters there are to visit.
        CLUSTERS clusters @ 0x14: u32,
        /// The bounds of the reference the lists answer: a pointer into
        /// the reference array's element.
        BOUNDS bounds @ 0x18: u32,
        /// The other list's next reference.
        OTHER_NEXT other_next @ 0x1c: u32,
        /// The collideable list's next reference.
        COLLIDEABLE_NEXT collideable_next @ 0x20: u32,
        /// The index of the cluster being visited.
        INDEX index @ 0x24: u32,
        /// The lists argument's bit 0.
        COLLIDEABLE collideable @ 0x28: u32,
        /// The cluster being visited.
        CLUSTER cluster @ 0x2c: u32,
    }
}

/// Where the cluster list sits in [`VisitFrame`]: `i16`s, up to `200`.
const VISIT_CLUSTERS: u32 = 0x30;
/// Where a reference's bounds sit in its element of the reference array.
const REFERENCE_BOUNDS: u32 = 0x0c;

guest_layout::layout! {
    /// A point in guest memory.
    pub struct Point: 0x0c {
        XYZ xyz @ 0x00: [f32; 3],
    }
}

guest_layout::layout! {
    /// An object's bounds in a cluster reference: its type and its sphere.
    pub struct Bounds: 0x14 {
        /// The object's type.
        KIND kind @ 0x00: u8,
        /// The sphere's centre.
        CENTRE centre @ 0x04: [f32; 3],
        /// The sphere's radius.
        RADIUS radius @ 0x10: f32,
    }
}

/// `bb050 (lists, types, location, centre, radius, out, capacity) -> ax`;
/// `ret 1c`. A zero `lists` or `types` argument becomes none, in its slot.
/// The location's cluster (`+4`), when not none, gives the clusters to
/// visit: the flood `14a5b0(cluster, centre, radius, 200, S+30)` when the
/// radius is above `0.0` (at most `200`), else the one cluster at `S+30`.
/// Each cluster's lists (bit 0 the collideable `b8940`, bit 1 the other
/// `b8a10`) are walked: each reference whose type bit is in `types`, whose
/// slot is not yet marked this generation, and whose bounds sphere
/// reaches the query's (SSE, retail's order) is appended to `out` while
/// fewer than `capacity` are there; a full `out` ends the visit with the
/// count in `ax` over the handle. Otherwise `ax` is the count over the
/// cluster index the walk stopped at. Each mark is `marks`' (retail's
/// `0x4de300 + 4 * slot` at [`Marks::RETAIL`]); a slot past them is
/// skipped as marked, with a gap.
pub async fn spatial_visit<H: Callout>(h: &mut H, marks: &Marks, entry: u32) -> u32 {
    let s = entry.wrapping_sub(VISIT_FRAME);
    let mut types = h.field(entry, VisitArgs::TYPES);
    h.set_field(s, VisitFrame::COUNT, 0);
    if types == 0 {
        types = NONE;
        h.set_field(entry, VisitArgs::TYPES, NONE);
    }
    let mut lists = h.field(entry, VisitArgs::LISTS);
    if lists == 0 {
        lists = NONE;
        h.set_field(entry, VisitArgs::LISTS, NONE);
    }
    let location = h.field(entry, VisitArgs::LOCATION);
    let cluster = h.field(location, Location::CLUSTER);
    let centre = h.field(entry, VisitArgs::CENTRE);
    h.set_field(s, VisitFrame::CLUSTERS, 0);
    let radius = h.field(entry, VisitArgs::RADIUS);
    let mut clusters = 0;
    if cluster != 0xffff {
        let zero = h.read_u32(ZERO);
        if Sse::new().above(f32::from_bits(radius), f32::from_bits(zero)) {
            let epoch = h.read_u32(FLOOD_EPOCH).wrapping_add(1);
            h.write_u32(FLOOD_EPOCH, epoch);
            let eax = (location & !0xffff) | u32::from(cluster);
            let array = s.wrapping_add(VISIT_CLUSTERS);
            h.write_u8(FLOOD_ACTIVE, 1);
            let c = GuestCall::new(CLUSTER_FLOOD)
                .eax(eax)
                .ecx(array)
                .edx(radius)
                .ebx(0)
                .edi(centre)
                .args([eax, centre, radius, 0x200, array])
                .reserve(VISIT_FRAME);
            let n = h.call("spatial visit flood 14a5b0", c).await.eax;
            h.write_u8(FLOOD_ACTIVE, 0);
            clusters = if i16_of(n) > 0x200 { 0x200 } else { n };
        } else {
            clusters = 1;
            h.write_u16(s.wrapping_add(VISIT_CLUSTERS), cluster);
        }
        h.set_field(s, VisitFrame::CLUSTERS, clusters);
    }
    let generation = h.read_u32(VISIT_GENERATION).wrapping_add(1);
    h.write_u32(VISIT_GENERATION, generation);
    h.write_u8(VISIT_ACTIVE, 1);
    h.set_field(s, VisitFrame::INDEX, 0);
    let mut count: u32 = 0;
    let mut eax: u32 = 0;
    if i16_of(clusters) > 0 {
        let q = Query {
            marks: *marks,
            types,
            centre,
            radius,
            out: h.field(entry, VisitArgs::OUT),
            capacity: h.field(entry, VisitArgs::CAPACITY) as i16,
        };
        h.set_field(s, VisitFrame::COLLIDEABLE, lists & 1);
        let mut index: u32 = 0;
        loop {
            let cluster = u32::from(h.read_u16(s.wrapping_add(VISIT_CLUSTERS).wrapping_add(sx16(index).wrapping_mul(2))));
            h.set_field(s, VisitFrame::CLUSTER, cluster);
            let bounds = VisitFrame::BOUNDS.at(s);
            if lists & 1 != 0 {
                h.write_u32(bounds, 0);
                let next = VisitFrame::COLLIDEABLE_NEXT.at(s);
                let c = GuestCall::new(CLUSTER_FIRST_COLLIDEABLE)
                    .eax(sx16(index))
                    .ecx(bounds)
                    .edx(sx16(cluster))
                    .ebx(next)
                    .esi(cluster)
                    .edi(centre)
                    .args([sx16(cluster), bounds])
                    .reserve(VISIT_FRAME);
                let first = h.call("spatial visit collideable b8940", c).await.eax;
                let list = List { array: LIST_COLLIDEABLE, next, collideable: true };
                if first != NONE
                    && let Some(full) = walk(h, s, &q, &list, first, &mut count)
                {
                    h.write_u8(VISIT_ACTIVE, 0);
                    return full;
                }
            }
            if lists & 2 != 0 {
                h.write_u32(bounds, 0);
                let next = VisitFrame::OTHER_NEXT.at(s);
                let c = GuestCall::new(CLUSTER_FIRST_OTHER)
                    .eax(sx16(cluster))
                    .edx(bounds)
                    .ebx(next)
                    .esi(cluster)
                    .edi(centre)
                    .args([sx16(cluster), bounds])
                    .reserve(VISIT_FRAME);
                let first = h.call("spatial visit other b8a10", c).await.eax;
                let list = List { array: LIST_OTHER, next, collideable: false };
                if first != NONE
                    && let Some(full) = walk(h, s, &q, &list, first, &mut count)
                {
                    h.write_u8(VISIT_ACTIVE, 0);
                    return full;
                }
            }
            index = index.wrapping_add(1);
            h.set_field(s, VisitFrame::INDEX, index);
            if i16_of(index) >= i16_of(clusters) {
                eax = index;
                break;
            }
        }
    }
    h.write_u8(VISIT_ACTIVE, 0);
    (eax & !0xffff) | (count & 0xffff)
}

/// One list from its first reference (`handle`, bounds at `[S+18]`, the
/// next reference in `list.next`). `Some(eax)` when `out` is full.
fn walk<H: Callout>(h: &mut H, s: u32, q: &Query, list: &List, handle: u32, count: &mut u32) -> Option<u32> {
    let mut bounds = h.field(s, VisitFrame::BOUNDS);
    let mut next = h.read_u32(list.next);
    let mut array = h.read_u32(list.array);
    let mut handle = handle;
    loop {
        let kind = h.field(bounds, Bounds::KIND);
        if q.types & (1u32 << (kind & 31)) != 0 {
            let generation = h.read_u32(q.marks.generation);
            if let Some(mark) = marks::at_or_gap(&q.marks, handle, "spatial visit bb050")
                && h.read_u32(mark) != generation
            {
                h.write_u32(mark, generation);
                if reaches(h, bounds, q, list.collideable) {
                    if i16_of(*count) >= q.capacity {
                        return Some((handle & !0xffff) | (*count & 0xffff));
                    }
                    let out = q.out.wrapping_add(sx16(*count).wrapping_mul(4));
                    h.write_u32(out, handle);
                    *count = count.wrapping_add(1);
                    h.set_field(s, VisitFrame::COUNT, *count);
                    array = h.read_u32(list.array);
                }
            }
        }
        if next == NONE {
            return None;
        }
        let size = h.field(array, DatumArray::ELEMENT_SIZE) as u32;
        let data = h.field(array, DatumArray::DATA);
        let record = (next & 0xffff).wrapping_mul(size).wrapping_add(data);
        next = h.field(record, Reference::NEXT);
        bounds = record.wrapping_add(REFERENCE_BOUNDS);
        handle = h.field(record, Reference::OBJECT);
        h.write_u32(list.next, next);
        if handle == NONE {
            return None;
        }
    }
}

/// Whether the bounds sphere at `bounds` (`+4` the centre, `+10` the
/// radius) reaches the query's: `(r + radius)^2` not below the squared
/// distance, ordered (`comiss; jb`). The collideable list subtracts z,
/// y, x and sums `zz + yy + xx`; the other z, x, y and `zz + xx + yy`.
fn reaches<H: Callout>(h: &H, bounds: u32, q: &Query, collideable: bool) -> bool {
    let [bx, by, bz] = h.field(bounds, Bounds::CENTRE);
    let [cx, cy, cz] = h.field(q.centre, Point::XYZ);
    let mut s = Sse::new();
    let z = s.sub(bz, cz);
    let (first, second) = if collideable {
        let y = s.sub(by, cy);
        let x = s.sub(bx, cx);
        (y, x)
    } else {
        let x = s.sub(bx, cx);
        let y = s.sub(by, cy);
        (x, y)
    };
    let r = h.field(bounds, Bounds::RADIUS);
    let zz = s.mul(z, z);
    let aa = s.mul(first, first);
    let bb = s.mul(second, second);
    let reach = s.add(r, f32::from_bits(q.radius));
    let partial = s.add(zz, aa);
    let distance = s.add(partial, bb);
    let rr = s.mul(reach, reach);
    s.at_least(rr, distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;
    use crate::lights::block_on;
    use guest_layout::entry::Regs;

    const ARRAY: u32 = 0x2000;
    const HEAP: u32 = 0x3000;
    const STATE: u32 = 0x3100;
    const ENTRY: u32 = 0x8000;
    const DONE: u32 = 0x5000;
    const MAIN: u32 = 0x9000;
    const EDI: u32 = 0x0d0d_0d0d;

    /// A heap of `free` bytes (no top, so nothing handed out) and an array
    /// of `max` slots, `high` of them under the high water and `active`
    /// live. The phase state asks nothing; its word is 0.
    fn world(free: u32, max: u32, high: u32, active: u32) -> Host {
        let mut m = Mem::new();
        m.write_u32(PHASE_STATE, STATE);
        m.write_u32(HEAP_STATE, HEAP);
        m.write_u32(HEAP + 0x2c, free);
        m.write_u32(points::OBJECTS.base, ARRAY);
        m.write_u32(ARRAY + 0x20, max);
        m.write_u32(ARRAY + 0x38, high);
        m.write_u32(ARRAY + 0x3c, active);
        // One pass for mode 3, ungated, with no `pre`.
        m.write_u32(COLLECT_TABLE - 8, 1 << 3);
        m.write_u32(COLLECT_TABLE + 4, MAIN);
        Host { mem: m, calls: Vec::new() }
    }

    struct Host {
        mem: Mem,
        calls: Vec<GuestCall>,
    }

    crate::damage::guest::fake::delegate_guest_mem!(Host, mem);

    impl Callout for Host {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            self.calls.push(c);
            Regs::default()
        }
    }

    /// `bf1c0` in mode 3: its answer and done byte.
    fn gate(h: &mut Host, limits: &ObjectLimits) -> (bool, u8) {
        let eax = collect_gate(h, limits, ENTRY, 3, DONE, EDI);
        assert_eq!(h.read_u32(ENTRY - 4), EDI, "mode 3 pushes edi");
        assert_eq!(eax & !0xff, ARRAY & !0xff);
        (eax & 0xff != 0, h.read_u8(DONE))
    }

    #[test]
    fn the_gate_thresholds_scale_with_a_raised_pool() {
        let retail = ObjectLimits::RETAIL;
        let raised = ObjectLimits::scaled(4096, 2 << 20);
        // 0x100 slots above the high water: room in 2,048 (not below
        // `cc`), short in 4,096 (below `199`).
        assert_eq!(gate(&mut world(0x10_0000, 0x800, 0x700, 0), &retail), (false, 0));
        assert_eq!(gate(&mut world(0x20_0000, 0x1000, 0xf00, 0), &raised), (true, 0));
        // `1a000` heap bytes free: room in 1 MiB, short in 2 MiB.
        assert_eq!(gate(&mut world(0x1_a000, 0x800, 0, 0), &retail), (false, 0));
        assert_eq!(gate(&mut world(0x1_a000, 0x1000, 0, 0), &raised), (true, 0));
        // `8000` free: another pass in both; the gated passes only below
        // the raised fortieth (`cccc`, retail's `6666`).
        assert_eq!(gate(&mut world(0x8000, 0x800, 0, 0), &retail), (true, 0));
        assert_eq!(gate(&mut world(0x8000, 0x1000, 0, 0), &raised), (true, 1));
        // `40` slots above the high water: gated in 4,096 (below `66`), not
        // in 2,048 (not below `33`).
        assert_eq!(gate(&mut world(0x20_0000, 0x800, 0x7c0, 0), &retail), (true, 0));
        assert_eq!(gate(&mut world(0x20_0000, 0x1000, 0xfc0, 0), &raised), (true, 1));
    }

    #[test]
    fn the_gate_answers_the_low_modes_without_the_counts() {
        let mut h = world(0, 0, 0, 0);
        h.write_u8(DONE, 1);
        assert_eq!(collect_gate(&mut h, &ObjectLimits::RETAIL, ENTRY, 1, DONE, EDI), 1);
        assert_eq!(h.read_u8(DONE), 0);
        assert_eq!(h.read_u32(ENTRY - 4), 0, "only mode 3 pushes edi");
        h.write_u16(STATE + 4, 0x1f);
        assert_eq!(collect_gate(&mut h, &ObjectLimits::RETAIL, ENTRY, 2, DONE, EDI), (STATE & !0xff) | 1);
        h.write_u16(STATE + 4, 0x1e);
        assert_eq!(collect_gate(&mut h, &ObjectLimits::RETAIL, ENTRY, 2, DONE, EDI), STATE & !0xff);
    }

    /// The modes `collect` picks: the main of mode 3's pass runs, or the
    /// collector ends (the phase state's word is below `32`) and answers
    /// the objects array.
    fn collect_mode(h: &mut Host, limits: &ObjectLimits) -> Option<u32> {
        let eax = block_on(collect(h, limits, ENTRY, 0, 0));
        if eax == ARRAY {
            assert!(h.calls.is_empty());
            return None;
        }
        let frame = limits.collect_frame();
        assert_eq!(h.read_u32(ENTRY - frame - 4), COLLECT_GATE_RETURN);
        let main = h.calls.iter().find(|c| c.target == MAIN).expect("the pass's main ran");
        assert_eq!(main.args[1..3], [ENTRY - frame + 0x214, limits.collect_scratch], "the scratch and its size");
        Some(main.args[0])
    }

    #[test]
    fn the_collector_thresholds_scale_with_a_raised_pool() {
        let retail = ObjectLimits::RETAIL;
        let raised = ObjectLimits::scaled(4096, 2 << 20);
        // `c0` slots free (less the active count): mode 3 in 4,096 (at
        // most `cc`), not in 2,048 (above `66`).
        assert_eq!(collect_mode(&mut world(0x20_0000, 0x1000, 0xf40, 0xf40), &raised), Some(3));
        assert_eq!(collect_mode(&mut world(0x10_0000, 0x800, 0x740, 0x740), &retail), None);
        // `1_0000` heap bytes free: mode 3 in 2 MiB (at most `1_9999`), not
        // in 1 MiB (above `cccc`).
        assert_eq!(collect_mode(&mut world(0x1_0000, 0x1000, 0, 0), &raised), Some(3));
        assert_eq!(collect_mode(&mut world(0x1_0000, 0x800, 0, 0), &retail), None);
    }

    #[test]
    fn the_collector_counts_its_mode_and_the_trigger_that_picked_it() {
        // Other tests run the collector at once: the counts only rise.
        let raised = ObjectLimits::scaled(4096, 2 << 20);
        let before = collect_counts::read();
        assert_eq!(collect_mode(&mut world(0x20_0000, 0x1000, 0xf40, 0xf40), &raised), Some(3));
        let after = collect_counts::read();
        assert!(after.mode_3_slots > before.mode_3_slots && after.passes > before.passes);
        assert_eq!(collect_mode(&mut world(0x1_0000, 0x1000, 0, 0), &raised), Some(3));
        assert!(collect_counts::read().mode_3_heap > after.mode_3_heap);
        let before = collect_counts::read();
        assert_eq!(collect_mode(&mut world(0x10_0000, 0x800, 0, 0), &ObjectLimits::RETAIL), None);
        assert!(collect_counts::read().idle > before.idle);
    }

    const DATA: u32 = 0x0020_0000;
    const BODIES: u32 = 0x0100_0000;
    const GLOBALS: u32 = 0x3200;
    const SCRATCH: u32 = 0x0080_0000;

    fn root(slot: u32) -> u32 {
        ((0xe000 + slot) << 16) | slot
    }

    /// `roots` root objects in one list, slot order; `parented` and
    /// `owned` pick the bodies with a parent (`+14`) and a `+d4`. The game
    /// globals' byte `+c` is `network`.
    fn roots(roots: u32, network: u8, parented: impl Fn(u32) -> bool, owned: impl Fn(u32) -> bool) -> Host {
        let mut h = world(0, 0, 0, 0);
        h.write_u32(ARRAY + 0x44, DATA);
        h.write_u32(GAME_GLOBALS, GLOBALS);
        h.write_u8(GLOBALS + 0xc, network);
        h.write_u32(STATE + 8, if roots == 0 { NONE } else { root(0) });
        for slot in 0..roots {
            let body = BODIES + slot * 0x100;
            h.write_u32(DATA + slot * 12 + 8, body);
            h.write_u32(body + 0x14, if parented(slot) { root(slot ^ 1) } else { NONE });
            h.write_u32(body + 0xd4, if owned(slot) { 7 } else { NONE });
            h.write_u32(body + 0x1c, if slot + 1 < roots { root(slot + 1) } else { NONE });
        }
        h.write_u32(SCRATCH, 0x5555_5555);
        h
    }

    fn gathered(h: &Host) -> Vec<u32> {
        (0..h.read_u32(SCRATCH)).map(|i| h.read_u32(SCRATCH + 4 + 4 * i)).collect()
    }

    #[test]
    fn the_gather_takes_the_unparented_roots_and_on_a_client_the_unowned() {
        let mut h = roots(6, 0, |s| s == 2, |s| s == 4);
        assert_eq!(collect_gather(&mut h, &ObjectLimits::RETAIL, SCRATCH), BODIES + 5 * 0x100, "the last body read");
        assert_eq!(gathered(&h), [0, 1, 3, 4, 5].map(root));
        let mut h = roots(6, 4, |s| s == 2, |s| s == 4);
        collect_gather(&mut h, &ObjectLimits::RETAIL, SCRATCH);
        assert_eq!(gathered(&h), [0, 1, 3, 5].map(root));
        let mut h = roots(0, 0, |_| false, |_| false);
        assert_eq!(collect_gather(&mut h, &ObjectLimits::RETAIL, SCRATCH), STATE, "an empty list answers the phase state");
        assert_eq!(h.read_u32(SCRATCH), 0);
    }

    /// Retail stops at `0x800` handles; a pool of 4,096 gathers them all,
    /// and the scratch `collect` hands it holds them.
    #[test]
    fn the_gather_holds_a_pool_of_4096() {
        let raised = ObjectLimits::scaled(4096, 2 << 20);
        let mut h = roots(4096, 0, |_| false, |_| false);
        assert_eq!(collect_gather(&mut h, &ObjectLimits::RETAIL, SCRATCH), BODIES + 0x7ff * 0x100, "stops before reading slot 800");
        assert_eq!(h.read_u32(SCRATCH), 0x800);
        assert_eq!(h.read_u32(SCRATCH + 4 + 4 * 0x800), 0, "nothing past retail's 2,048");
        let mut h = roots(4096, 0, |_| false, |_| false);
        assert_eq!(collect_gather(&mut h, &raised, SCRATCH), BODIES + 4095 * 0x100);
        let all = gathered(&h);
        assert_eq!(all.len(), 4096);
        assert!(all.iter().enumerate().all(|(s, &r)| r == root(s as u32)));
        assert!(4 + 4 * 4096 <= raised.collect_scratch, "the scratch holds the count and every handle");
        // A longer list than the pool stops at the pool.
        let mut h = roots(4100, 0, |_| false, |_| false);
        collect_gather(&mut h, &raised, SCRATCH);
        assert_eq!(h.read_u32(SCRATCH), 4096);
    }
}
