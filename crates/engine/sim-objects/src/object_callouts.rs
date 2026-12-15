//! The walks' callouts `a9570`, `108a90`, `fd910`, `bf380` and `bb050` as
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
//! | [`collect`] | `()`; `ret` | `2a04` (`_chkstk`), then `ebx`, `ebp`, `esi`, `edi` | `bf1c0`, each pass's `pre` and `main` |
//! | [`spatial_visit`] | `(lists, types, location, centre, radius, out, capacity) -> ax`; `ret 1c` | `420`, then `ebx`, `ebp`, `esi`, `edi` | `14a5b0`, `b8940`, `b8a10` |
//!
//! Each returns the `eax` retail leaves; the callers read `al` or `ax`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use guest_layout::points;

use crate::callout::Callout;
use crate::sse::Sse;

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
/// `bf1c0 (eax mode, esi done) -> al`; `ret`.
pub const COLLECT_GATE: u32 = points::OBJECTS_COLLECT_GATE.base;
/// `14a5b0 (cluster, centre, radius, capacity, out) -> ax`; `ret 14`.
pub const CLUSTER_FLOOD: u32 = points::COLLISION_CLUSTER_FLOOD.base;
/// `b8940 (ebx next; cluster, bounds) -> eax`; `ret 8`.
pub const CLUSTER_FIRST_COLLIDEABLE: u32 = points::OBJECT_CLUSTER_FIRST_COLLIDEABLE.base;
/// `b8a10 (ebx next; cluster, bounds) -> eax`; `ret 8`.
pub const CLUSTER_FIRST_OTHER: u32 = points::OBJECT_CLUSTER_FIRST_OTHER.base;

/// Every fixed guest function the five kernels call. The type slots and
/// the collector's passes are called at addresses read from their tables.
pub const GUEST_CALLS: [u32; 11] = [
    REPLICATED_ATTACHED,
    REPLICATED_READ,
    REPLICATED_POSITION,
    REPLICATED_MOTION,
    REPLICATED_REPORT,
    ITERATOR_NEXT,
    DEFERRED_FIRE_ONE,
    COLLECT_GATE,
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
/// `[0x45dbd8]`: `0.0`, the radius the visit floods above.
pub const ZERO: u32 = 0x0045_dbd8;
/// The visit's active byte, generation and per-slot marks.
pub const VISIT_ACTIVE: u32 = 0x004d_e2f8;
pub const VISIT_GENERATION: u32 = 0x004d_e2fc;
pub const VISIT_MARKS: u32 = 0x004d_e300;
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
/// `bf380`'s: the probe's `2a04`, `ebx`, `ebp`, `esi`, `edi`. Its `S` is
/// `E - COLLECT_FRAME`.
pub const COLLECT_FRAME: u32 = 0x2a14;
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

/// `a9570 (object: eax)`; `ret`. `E-28` is a 40-byte record. Nothing unless
/// body `+d8` bit 0 is set (`eax` is the header index times 3 then). An
/// attached object (`+14` not none) goes to `a9640`. Otherwise the record
/// is zeroed and filled by `a9820(record)`; record bit 0 runs `a9a70`,
/// bit 1 `a9b40(record)`, and either runs `a99f0(record)`, whose zero first
/// record word, or neither bit, clears `+d8` bit 0. `ebx` is the entry's.
pub async fn replicated_transform<H: Callout>(h: &mut H, entry: u32, ebx: u32, object: u32) -> u32 {
    let body = h.body(Datum(object));
    if h.read_u8(body.wrapping_add(0xd8)) & 1 == 0 {
        return (object & 0xffff) * 3;
    }
    if h.read_u32(body.wrapping_add(0x14)) != NONE {
        let c = GuestCall::new(REPLICATED_ATTACHED).edi(object).reserve(REPLICATED_FRAME);
        return h.call("replicated transform attached a9640", c).await.eax;
    }
    let record = entry.wrapping_sub(0x28);
    for k in 0..10 {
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
    if h.read_u8(record) & 1 != 0 {
        let c = GuestCall::new(REPLICATED_POSITION).eax(object).edx(record).reserve(REPLICATED_RECORD_FRAME);
        h.call("replicated transform position a9a70", c).await;
        ran = true;
    }
    let mut report = ran;
    if h.read_u8(record) & 2 != 0 {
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
        eax = h.read_u32(record);
        if eax != 0 {
            return eax;
        }
    }
    let flags = h.read_u8(body.wrapping_add(0xd8));
    h.write_u8(body.wrapping_add(0xd8), flags & 0xfe);
    eax
}

/// `108a90 (object: ebx, a, b) -> al`; `ret 8`. The object's descriptor
/// (`movsx` of body `+aa`) lists its ancestry at `+84`, zero ended; each
/// type's slot `+2c`, while `al` is still 1, is called `(object, a, b)`
/// (`ret c`) and its `al` kept. `al` starts 1 over the body's address;
/// `ebp` is `b` at each call (a register no guest call sets).
pub async fn type_new<H: Callout>(h: &mut H, object: u32, a: u32, b: u32) -> u32 {
    let body = h.body(Datum(object));
    let kind = h.read_u8(body.wrapping_add(0xaa)) as i8 as i32 as u32;
    let descriptor = h.read_u32(kind.wrapping_mul(4).wrapping_add(DESCRIPTORS));
    let mut eax = low(body, 1);
    let mut at = descriptor.wrapping_add(0x84);
    if h.read_u32(at) == 0 {
        return eax;
    }
    let mut index: u32 = 0;
    loop {
        let slot = h.read_u32(h.read_u32(at).wrapping_add(0x2c));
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
        at = descriptor.wrapping_add(sx16(index).wrapping_mul(4)).wrapping_add(0x84);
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
    let iterator = entry.wrapping_sub(0x10);
    h.write_u32(entry.wrapping_sub(4), 0x8686_8686);
    h.write_u32(iterator, 4);
    h.write_u8(iterator.wrapping_add(4), 2);
    h.write_u16(iterator.wrapping_add(6), 0);
    h.write_u32(iterator.wrapping_add(8), NONE);
    let mut next = GuestCall::new(ITERATOR_NEXT).eax(iterator).args([iterator]).reserve(DEFERRED_FRAME);
    loop {
        let body = h.call("deferred fire next baeb0", next).await.eax;
        h.write_u32(entry.wrapping_sub(DEFERRED_FRAME), body);
        if body == 0 {
            return 0;
        }
        if h.read_u8(body.wrapping_add(0x16c)) & 1 != 0 {
            let handle = h.read_u32(iterator.wrapping_add(8));
            let c = GuestCall::new(DEFERRED_FIRE_ONE).eax(body).ecx(handle).args([handle]).reserve(DEFERRED_FRAME);
            h.call("deferred fire fd980", c).await;
        }
        next = GuestCall::new(ITERATOR_NEXT).edx(iterator).args([iterator]).reserve(DEFERRED_FRAME);
    }
}

/// `bf380`; `ret`. `S = E - 2a14`: the done bytes `S+12` (a pass's) and
/// `S+13` (the gate's), the buffer `S+14` (`200`), the scratch `S+214`
/// (`2800`). The stack probe leaves its return address at `E-4` and the
/// entry `ecx` at `E-8`; it is no guest call here.
///
/// The mode: with phase state `+1` set, 1 when `+2` is clear, else 0;
/// otherwise 3 when the heap's free space (`+2c` less `[+38] - +28 + +38`)
/// is at most `cccc` or at most `66` object slots are free (`800 - [objects
/// +3c]`), none (the end) when the state's word `+4` is below `32`, else
/// 2. Then the passes from `440578` while `bf1c0(mode)` answers yes: a pass
/// whose type bits hold the mode (and, gated, only with the gate's done
/// byte set) calls `pre(mode, scratch, 2800)` once (`ret c`) and
/// `main(mode, scratch, 2800, S+12, buffer, 200)` (`ret 18`); a set `S+12`
/// repeats the pass. The phase state's `+1` and `+2` are cleared at every
/// end. `ebx`, `ecx` are the entry's; `ecx` reaches `bf1c0`, which writes
/// only `cl`, so each call passes what retail holds there.
pub async fn collect<H: Callout>(h: &mut H, entry: u32, ebx: u32, ecx: u32) -> u32 {
    h.write_u32(entry.wrapping_sub(4), COLLECT_PROBE_RETURN);
    h.write_u32(entry.wrapping_sub(8), ecx);
    let s = entry.wrapping_sub(COLLECT_FRAME);
    let state = h.read_u32(PHASE_STATE);
    let mut ecx = ecx;
    let mode;
    if h.read_u8(state.wrapping_add(1)) != 0 {
        let full = h.read_u8(state.wrapping_add(2));
        ecx = low(ecx, full.into());
        mode = u32::from(full == 0);
    } else {
        let heap = h.read_u32(HEAP_STATE);
        let top = h.read_u32(heap.wrapping_add(0x38));
        let used = if top != 0 {
            h.read_u32(top).wrapping_sub(h.read_u32(heap.wrapping_add(0x28))).wrapping_add(top)
        } else {
            0
        };
        ecx = h.read_u32(heap.wrapping_add(0x2c)).wrapping_sub(used);
        if ecx as i32 <= 0xcccc {
            mode = 3;
        } else {
            let objects = h.read_u32(points::OBJECTS.base);
            ecx = h.read_u32(objects.wrapping_add(0x3c));
            if 0x800u32.wrapping_sub(ecx) as i32 <= 0x66 {
                mode = 3;
            } else if (h.read_u16(state.wrapping_add(4)) as i16) < 0x32 {
                clear_asked(h, state);
                return objects;
            } else {
                mode = 2;
            }
        }
    }
    let done = s.wrapping_add(0x13);
    let pass_done = s.wrapping_add(0x12);
    let scratch = s.wrapping_add(0x214);
    h.write_u8(done, 0);
    let mut pre_ran = false;
    let mut pass = COLLECT_TABLE;
    loop {
        if h.read_u32(pass.wrapping_add(4)) == 0 {
            let state = h.read_u32(PHASE_STATE);
            clear_asked(h, state);
            return 0;
        }
        let gate = GuestCall::new(COLLECT_GATE).eax(mode).ecx(ecx).esi(done).reserve(COLLECT_FRAME);
        if h.call("collect gate bf1c0", gate).await.eax & 0xff == 0 {
            let state = h.read_u32(PHASE_STATE);
            clear_asked(h, state);
            return state;
        }
        ecx = mode;
        let bit = 1u32 << (mode & 31);
        let runs = h.read_u32(pass.wrapping_sub(8)) & bit != 0
            && (h.read_u8(pass.wrapping_sub(4)) == 0 || h.read_u8(done) != 0);
        if runs {
            if !pre_ran {
                let pre = h.read_u32(pass);
                if pre != 0 {
                    let c = GuestCall::new(pre)
                        .eax(pre)
                        .ecx(scratch)
                        .edx(bit)
                        .ebx(low(ebx, 0))
                        .esi(done)
                        .edi(pass)
                        .args([mode, scratch, 0x2800])
                        .reserve(COLLECT_FRAME);
                    h.call("collect pass pre", c).await;
                }
                pre_ran = true;
            }
            h.write_u8(pass_done, 0);
            let main = h.read_u32(pass.wrapping_add(4));
            let c = GuestCall::new(main)
                .eax(pass_done)
                .ecx(scratch)
                .edx(s.wrapping_add(0x14))
                .ebx(low(ebx, 1))
                .esi(done)
                .edi(pass)
                .args([mode, scratch, 0x2800, pass_done, s.wrapping_add(0x14), 0x200])
                .reserve(COLLECT_FRAME);
            ecx = h.call("collect pass main", c).await.ecx;
            if h.read_u8(pass_done) != 0 {
                continue;
            }
        }
        pass = pass.wrapping_add(0x10);
        pre_ran = false;
    }
}

fn clear_asked<H: Callout>(h: &mut H, state: u32) {
    h.write_u8(state.wrapping_add(1), 0);
    h.write_u8(state.wrapping_add(2), 0);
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
    types: u32,
    centre: u32,
    radius: u32,
    out: u32,
    capacity: i16,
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
/// cluster index the walk stopped at.
pub async fn spatial_visit<H: Callout>(h: &mut H, entry: u32) -> u32 {
    let s = entry.wrapping_sub(VISIT_FRAME);
    let arg = move |k: u32| entry.wrapping_add(4 + 4 * k);
    let mut types = h.read_u32(arg(1));
    h.write_u32(s.wrapping_add(0x10), 0);
    if types == 0 {
        types = NONE;
        h.write_u32(arg(1), NONE);
    }
    let mut lists = h.read_u32(arg(0));
    if lists == 0 {
        lists = NONE;
        h.write_u32(arg(0), NONE);
    }
    let location = h.read_u32(arg(2));
    let cluster = h.read_u16(location.wrapping_add(4));
    let centre = h.read_u32(arg(3));
    h.write_u32(s.wrapping_add(0x14), 0);
    let radius = h.read_u32(arg(4));
    let mut clusters = 0;
    if cluster != 0xffff {
        let zero = h.read_u32(ZERO);
        if Sse::new().above(f32::from_bits(radius), f32::from_bits(zero)) {
            let epoch = h.read_u32(FLOOD_EPOCH).wrapping_add(1);
            h.write_u32(FLOOD_EPOCH, epoch);
            let eax = (location & !0xffff) | u32::from(cluster);
            let array = s.wrapping_add(0x30);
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
            h.write_u16(s.wrapping_add(0x30), cluster);
        }
        h.write_u32(s.wrapping_add(0x14), clusters);
    }
    let generation = h.read_u32(VISIT_GENERATION).wrapping_add(1);
    h.write_u32(VISIT_GENERATION, generation);
    h.write_u8(VISIT_ACTIVE, 1);
    h.write_u32(s.wrapping_add(0x24), 0);
    let mut count: u32 = 0;
    let mut eax: u32 = 0;
    if i16_of(clusters) > 0 {
        let q = Query {
            types,
            centre,
            radius,
            out: h.read_u32(arg(5)),
            capacity: h.read_u16(arg(6)) as i16,
        };
        h.write_u32(s.wrapping_add(0x28), lists & 1);
        let mut index: u32 = 0;
        loop {
            let cluster = u32::from(h.read_u16(s.wrapping_add(0x30).wrapping_add(sx16(index).wrapping_mul(2))));
            h.write_u32(s.wrapping_add(0x2c), cluster);
            let bounds = s.wrapping_add(0x18);
            if lists & 1 != 0 {
                h.write_u32(bounds, 0);
                let next = s.wrapping_add(0x20);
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
                let next = s.wrapping_add(0x1c);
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
            h.write_u32(s.wrapping_add(0x24), index);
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
    let mut bounds = h.read_u32(s.wrapping_add(0x18));
    let mut next = h.read_u32(list.next);
    let mut array = h.read_u32(list.array);
    let mut handle = handle;
    loop {
        let kind = h.read_u8(bounds);
        if q.types & (1u32 << (kind & 31)) != 0 {
            let generation = h.read_u32(VISIT_GENERATION);
            let mark = VISIT_MARKS.wrapping_add((handle & 0xffff) * 4);
            if h.read_u32(mark) != generation {
                h.write_u32(mark, generation);
                if reaches(h, bounds, q, list.collideable) {
                    if i16_of(*count) >= q.capacity {
                        return Some((handle & !0xffff) | (*count & 0xffff));
                    }
                    let out = q.out.wrapping_add(sx16(*count).wrapping_mul(4));
                    h.write_u32(out, handle);
                    *count = count.wrapping_add(1);
                    h.write_u32(s.wrapping_add(0x10), *count);
                    array = h.read_u32(list.array);
                }
            }
        }
        if next == NONE {
            return None;
        }
        let size = h.read_u32(array.wrapping_add(0x24));
        let data = h.read_u32(array.wrapping_add(0x44));
        let record = (next & 0xffff).wrapping_mul(size).wrapping_add(data);
        next = h.read_u32(record.wrapping_add(8));
        bounds = record.wrapping_add(0xc);
        handle = h.read_u32(record.wrapping_add(4));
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
    let f = |at: u32| f32::from_bits(h.read_u32(at));
    let (b, c) = (bounds, q.centre);
    let mut s = Sse::new();
    let z = s.sub(f(b.wrapping_add(0xc)), f(c.wrapping_add(8)));
    let (first, second) = if collideable {
        let y = s.sub(f(b.wrapping_add(8)), f(c.wrapping_add(4)));
        let x = s.sub(f(b.wrapping_add(4)), f(c));
        (y, x)
    } else {
        let x = s.sub(f(b.wrapping_add(4)), f(c));
        let y = s.sub(f(b.wrapping_add(8)), f(c.wrapping_add(4)));
        (x, y)
    };
    let r = f(b.wrapping_add(0x10));
    let zz = s.mul(z, z);
    let aa = s.mul(first, first);
    let bb = s.mul(second, second);
    let reach = s.add(r, f32::from_bits(q.radius));
    let partial = s.add(zz, aa);
    let distance = s.add(partial, bb);
    let rr = s.mul(reach, reach);
    s.at_least(rr, distance)
}
