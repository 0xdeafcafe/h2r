//! The lifted readers of the object visit marks, as typed kernels over a
//! [`GuestMem`] or [`Callout`] host (docs/engine/sim-objects/object-update.md,
//! "Visit marks"), read at their addresses in the retail image. Each takes
//! every mark from a [`Marks`] (the entries pass
//! [`crate::marks::current`]), so a pool past 2,048 slots marks its own
//! array; at [`Marks::RETAIL`] each reads and writes what retail does.
//!
//! | Kernel | Retail | Frame below `E` | Guest calls |
//! |---|---|---|---|
//! | [`cluster_objects`] | `(lists, count, clusters, capacity, out) -> ax`; `ret 14` | `c`, then `ebx`, `ebp`, `esi`, `edi` | none |
//! | [`mark_object`] | `(object: eax) -> al`; `ret` | `esi` | none |
//! | [`marker_children`] | `(object: esi, name: eax, a, b) -> eax`; `ret 8` | `70`, then `ebp`, `ebx`, `edi` | `b8d30`, `b9a90`, `b8ee0` |
//! | [`aim_candidates`] | `(params, cluster, point, direction, a, candidates, b) -> eax`; `ret 1c` | the probe's `2410`, then `ebp`, `edi`, `ebx`, `esi` | `14a6d0`, `1a5910`, `1a5c00` (`bb430`, `16bc00` and `1a56c0` run as Rust) |
//! | [`players_bsp_switch`] | `()`; `ret` | `3c`, then `ebx`, `ebp`, `esi`, `edi` | `b9dd0`, `b75a0`, `168f40`, `df5f0`, `6b380`, `1c7e70`, `14e0f0`, `152340` (`16bc00` runs as Rust) |
//!
//! A slot past the marks is a gap (logged once per walk) and counts as
//! marked: the object is skipped and nothing is written past the array.
//! Retail does no bound check, and within the pool the address is
//! retail's `base + 4 * slot`.

use guest_layout::entry::GuestCall;
use guest_layout::{DatumArray, Off, Player, global, points};
use x87::abi::{self as fp, X87Abi, unary_op};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::marks::{self, Marks};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::CONTROL_WORD;
use crate::sse::Sse;

mod aim;

pub use aim::{COMPUTE_TARGETS, SHOULD_AIM_AT};

const NONE: u32 = u32::MAX;

/// The heads and the reference array of the collideable list (`b8940`'s).
pub const HEADS_COLLIDEABLE: u32 = 0x004d_e2e0;
pub const LIST_COLLIDEABLE: u32 = 0x004d_e2e4;
/// The same for the other list (`b8a10`'s).
pub const HEADS_OTHER: u32 = 0x004d_e2d4;
pub const LIST_OTHER: u32 = 0x004d_e2d8;
/// `bb430`'s frame below `E`: `sub esp, c`, `ebx`, `ebp`, `esi`, `edi`.
pub const CLUSTER_OBJECTS_FRAME: u32 = 0x1c;
/// `13c5a0`'s frame below `E` at its `b8d30` call: `sub esp, 70`, `ebp`,
/// `ebx`.
pub const MARKER_CHILDREN_FRAME: u32 = 0x78;
/// The same at its `b9a90` and `b8ee0` calls: and `edi`.
pub const MARKER_CHILDREN_LOOP_FRAME: u32 = 0x7c;
/// `b8d30 (ebx out, cl; object, name, capacity) -> ax`; `ret c`.
pub const MARKER_TRANSFORMS: u32 = points::SIM_MARKER_TRANSFORMS.base;
/// `b9a90 (ebx object)`; `ret`: the object leaves its parent.
pub const DETACH: u32 = points::OBJECT_UNPARENT.base;
/// `b8ee0 (eax; parent, a, child)`; `ret c`: the child attaches to the
/// parent.
pub const ATTACH: u32 = points::OBJECT_ATTACH.base;

/// Every fixed guest function the kernels call.
pub const GUEST_CALLS: [u32; 14] = [
    MARKER_TRANSFORMS,
    DETACH,
    ATTACH,
    CONE_FLOOD,
    SHOULD_AIM_AT,
    COMPUTE_TARGETS,
    WORLD_POSITION,
    SET_POSITION,
    POINT_TEST,
    UNIT_PLACEMENT,
    PLAYER_NEXT,
    SWITCH_PLAYER,
    SWITCH_MOVE,
    SWITCH_AFTER,
];

guest_layout::layout! {
    /// One element of a cluster list's reference array.
    pub struct Reference: 0x0c {
        /// The object the cluster holds.
        OBJECT object @ 0x04: u32,
        /// The cluster's next reference, none at the end.
        NEXT next @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// One element of the objects array (the data is the slots, the body
    /// the object's record).
    pub struct ObjectSlot: 0x0c {
        /// The object's body.
        BODY body @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// The word of a player's element the structure switch clears.
    pub struct PlayerRow: 0x21c {
        /// Word the structure switch clears to none in every row.
        CLEARED cleared @ 0x2a: u16,
    }
}

guest_layout::layout! {
    /// [`cluster_objects`]'s stack arguments, above the return address at
    /// `E`.
    pub struct ClusterObjectsArgs: 0x18 {
        /// Bit 0 the collideable list, bit 1 the other; zero becomes none.
        LISTS lists @ 0x04: u32,
        /// How many clusters `clusters` holds.
        COUNT count @ 0x08: u16,
        /// The cluster indices, `i16` each.
        CLUSTERS clusters @ 0x0c: u32,
        /// How many objects `out` takes.
        CAPACITY capacity @ 0x10: u16,
        /// The objects found, one handle each.
        OUT out @ 0x14: u32,
    }
}

guest_layout::layout! {
    /// The locals of [`cluster_objects`] below `E`; the five arguments sit
    /// above it.
    pub struct ClusterObjectsFrame: 0x1c {
        /// The index in `clusters` of the cluster being listed.
        INDEX index @ 0x10: u32,
        /// The lists argument's bit 0.
        COLLIDEABLE collideable @ 0x14: u32,
        /// The cluster being listed.
        CLUSTER cluster @ 0x18: u32,
    }
}

fn i16_of(v: u32) -> i16 {
    v as u16 as i16
}

fn sx16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

/// `bb430 (lists, count, clusters, capacity, out) -> ax`; `ret 14`. Every
/// object referenced in the `count` clusters of the `i16` array
/// `clusters`, once: the collideable list under `lists` bit 0, then the
/// other under bit 1 (a zero `lists` becomes none, in its slot). The walk
/// bumps the generation, holds the in-use byte, and marks each object it
/// reaches; an unmarked one is appended to `out` while fewer than
/// `capacity` are there. A full `out` ends the walk after marking the
/// object it could not add. No distance or type test. `ax` is the count;
/// above it retail leaves the collideable array's pointer, or the first
/// argument when `count` is not above zero.
pub fn cluster_objects<H: GuestMem>(h: &mut H, marks: &Marks, entry: u32) -> u32 {
    let s = entry.wrapping_sub(CLUSTER_OBJECTS_FRAME);
    let first = h.field(entry, ClusterObjectsArgs::LISTS);
    let mut lists = first;
    if lists == 0 {
        lists = NONE;
        h.set_field(entry, ClusterObjectsArgs::LISTS, NONE);
    }
    let generation = h.read_u32(marks.generation).wrapping_add(1);
    h.write_u32(marks.generation, generation);
    h.write_u8(marks.active, 1);
    h.set_field(s, ClusterObjectsFrame::INDEX, 0);
    let mut eax = first;
    let mut found: u32 = 0;
    if i16_of(u32::from(h.field(entry, ClusterObjectsArgs::COUNT))) > 0 {
        eax = h.read_u32(LIST_COLLIDEABLE);
        h.set_field(s, ClusterObjectsFrame::COLLIDEABLE, lists & 1);
        let mut index: u32 = 0;
        loop {
            let clusters = h.field(entry, ClusterObjectsArgs::CLUSTERS);
            let cluster = sx16(u32::from(h.read_u16(clusters.wrapping_add(sx16(index).wrapping_mul(2)))));
            h.set_field(s, ClusterObjectsFrame::CLUSTER, cluster);
            let mut walk = Walk { marks, entry, found: &mut found, eax: &mut eax };
            if lists & 1 != 0 && walk.list(h, HEADS_COLLIDEABLE, None, cluster) {
                break;
            }
            if lists & 2 != 0 && walk.list(h, HEADS_OTHER, Some(LIST_OTHER), cluster) {
                break;
            }
            index = index.wrapping_add(1);
            h.set_field(s, ClusterObjectsFrame::INDEX, index);
            if i16_of(index) >= i16_of(u32::from(h.field(entry, ClusterObjectsArgs::COUNT))) {
                break;
            }
        }
    }
    h.write_u8(marks.active, 0);
    (eax & !0xffff) | (found & 0xffff)
}

/// One cluster list of [`cluster_objects`].
struct Walk<'a> {
    marks: &'a Marks,
    entry: u32,
    /// The count, retail's `ebp`.
    found: &'a mut u32,
    /// Retail's `eax`: the collideable array's pointer as last read.
    eax: &'a mut u32,
}

impl Walk<'_> {
    /// The list at `heads` for `cluster`; its reference array is the one
    /// `array` names (re-read at each record), or with `None` the
    /// collideable array in [`Walk::eax`]. Whether `out` filled.
    fn list<H: GuestMem>(&mut self, h: &mut H, heads: u32, array: Option<u32>, cluster: u32) -> bool {
        let head = h.read_u32(h.read_u32(heads).wrapping_add(cluster.wrapping_mul(4)));
        if head == NONE {
            return false;
        }
        let (mut next, mut handle) = self.record(h, array, head);
        while handle != NONE {
            let generation = h.read_u32(self.marks.generation);
            if let Some(mark) = marks::at_or_gap(self.marks, handle, "cluster objects bb430")
                && h.read_u32(mark) != generation
            {
                let capacity = h.field(self.entry, ClusterObjectsArgs::CAPACITY);
                h.write_u32(mark, generation);
                if i16_of(*self.found) >= capacity as i16 {
                    return true;
                }
                let out = h.field(self.entry, ClusterObjectsArgs::OUT);
                h.write_u32(out.wrapping_add(sx16(*self.found).wrapping_mul(4)), handle);
                *self.eax = h.read_u32(LIST_COLLIDEABLE);
                *self.found = self.found.wrapping_add(1);
            }
            if next == NONE {
                break;
            }
            (next, handle) = self.record(h, array, next);
        }
        false
    }

    /// The reference `datum` names: its next reference and its handle.
    fn record<H: GuestMem>(&self, h: &H, array: Option<u32>, datum: u32) -> (u32, u32) {
        let array = array.map_or(*self.eax, |at| h.read_u32(at));
        let size = h.field(array, DatumArray::ELEMENT_SIZE) as u32;
        let data = h.field(array, DatumArray::DATA);
        let record = (datum & 0xffff).wrapping_mul(size).wrapping_add(data);
        (h.field(record, Reference::NEXT), h.field(record, Reference::OBJECT))
    }
}

/// The body of the object `handle` names, in the objects array whose data
/// is `data`.
pub(crate) fn object_body<H: GuestMem>(h: &H, data: u32, handle: u32) -> u32 {
    h.field(data.wrapping_add((handle & 0xffff).wrapping_mul(ObjectSlot::SIZE)), ObjectSlot::BODY)
}

/// `bec70 (object: eax) -> al`; `ret`: marks `object` with the current
/// generation (no bump); `al` 1 when it was not marked, else 0 (and 0 for
/// a slot past the marks). Above `al` retail leaves the slot,
/// `object & 0xff00`.
pub fn mark_object<H: GuestMem>(h: &mut H, marks: &Marks, object: u32) -> u32 {
    let generation = h.read_u32(marks.generation);
    let slot = object & 0xffff;
    if let Some(mark) = marks::at_or_gap(marks, object, "mark object bec70")
        && h.read_u32(mark) != generation
    {
        h.write_u32(mark, generation);
        return (slot & !0xff) | 1;
    }
    slot & !0xff
}

guest_layout::layout! {
    /// [`marker_children`]'s stack arguments, above the return address at
    /// `E`.
    pub struct MarkerChildrenArgs: 0x0c {
        /// Handed to the attach.
        A a @ 0x04: u32,
        /// Loaded into `eax` for the attach.
        B b @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// The marker record `b8d30` fills in [`marker_children`]'s frame.
    pub struct MarkerRecord: 0x70 {
        /// The marker's node.
        NODE node @ 0x00: u16,
    }
}

/// `13c5a0 (object: esi, name: eax, a, b) -> eax`; `ret 8`. With `object`
/// not none, `b8d30` fills one marker record named `name` at `E-70`
/// (`cl` 0); when it answers one (`ax`), the walk bumps the generation,
/// holds the in-use byte and visits `object`'s children (`+10` the first,
/// each child's `+c` the next, read before the calls). Each child not yet
/// marked is marked, and when its `+18` byte (sign-extended) equals the
/// record's first word it leaves its parent (`b9a90`, `ebx` the child)
/// and attaches again (`b8ee0 (eax b; object, a, child)`). `eax` is what
/// retail leaves: the entry's with `object` none, `b8d30`'s when it found
/// no marker, else the last child's slot or `b8ee0`'s answer (the
/// objects' data pointer with no child).
pub async fn marker_children<H: Callout>(h: &mut H, marks: &Marks, entry: u32, regs: MarkerRegs) -> u32 {
    let MarkerRegs { object, name, ecx } = regs;
    let b = h.field(entry, MarkerChildrenArgs::B);
    if object == NONE {
        return name;
    }
    let record = entry.wrapping_sub(0x70);
    let c = GuestCall::new(MARKER_TRANSFORMS)
        .eax(name)
        .ecx(ecx & !0xff)
        .ebx(record)
        .esi(object)
        .args([object, name, 1])
        .reserve(MARKER_CHILDREN_FRAME);
    let found = h.call("marker children b8d30", c).await.eax;
    if found as u16 != 1 {
        return found;
    }
    let data = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
    let body = object_body(h, data, object);
    let mut child = h.field(body, ObjectCore::FIRST_CHILD).0;
    let mut generation = h.read_u32(marks.generation).wrapping_add(1);
    h.write_u32(marks.generation, generation);
    h.write_u8(marks.active, 1);
    let mut eax = data;
    while child != NONE {
        let data = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
        let slot = child & 0xffff;
        eax = slot;
        let mark = marks::at_or_gap(marks, child, "marker children 13c5a0");
        let child_body = object_body(h, data, child);
        let next = h.field(child_body, ObjectCore::NEXT_SIBLING).0;
        if let Some(mark) = mark
            && h.read_u32(mark) != generation
        {
            h.write_u32(mark, generation);
            let node = h.field(child_body, ObjectCore::PARENT_NODE) as i16 as u16;
            if node == h.field(record, MarkerRecord::NODE) {
                let edx = (generation & !0xffff) | u32::from(node);
                let c = GuestCall::new(DETACH)
                    .eax(slot)
                    .ecx(child_body)
                    .edx(edx)
                    .ebx(child)
                    .esi(object)
                    .edi(next)
                    .reserve(MARKER_CHILDREN_LOOP_FRAME);
                h.call("marker children b9a90", c).await;
                // Retail reads `a` here, after `b9a90`.
                let a = h.field(entry, MarkerChildrenArgs::A);
                let c = GuestCall::new(ATTACH)
                    .eax(b)
                    .ebx(child)
                    .esi(object)
                    .edi(next)
                    .args([object, a, child])
                    .reserve(MARKER_CHILDREN_LOOP_FRAME);
                eax = h.call("marker children b8ee0", c).await.eax;
            }
        }
        child = next;
        generation = h.read_u32(marks.generation);
    }
    h.write_u8(marks.active, 0);
    eax
}

/// [`marker_children`]'s registers at entry.
#[derive(Clone, Copy, Debug)]
pub struct MarkerRegs {
    /// `esi`.
    pub object: u32,
    /// `eax`: the marker's name.
    pub name: u32,
    /// `ecx`: `b8d30` gets it with `cl` cleared.
    pub ecx: u32,
}

/// `1a54a0`'s frame below `E` at retail's marks: the stack probe's
/// `2410`. Its `S` is `E - aim_frame(marks)`, this at [`Marks::RETAIL`].
pub const AIM_CANDIDATES_FRAME: u32 = aim_frame(&Marks::RETAIL);
/// The same at its calls: and `ebp`, `edi`, `ebx`, `esi`.
pub const AIM_CANDIDATES_CALL_FRAME: u32 = AIM_CANDIDATES_FRAME + 0x10;

/// The object list's capacity: retail's `800` (`push 800` at
/// `0x1a5595`), or one word per slot of a larger pool, so `bb430` can list
/// every object a cone reaches and the players' roots still fit after.
pub const fn aim_object_capacity(marks: &Marks) -> u32 {
    if marks.slots > AIM_OBJECT_CAPACITY { marks.slots } else { AIM_OBJECT_CAPACITY }
}

/// `1a54a0`'s frame below `E`: the floats (`S..S+10`), the cluster list
/// (`S+10`, `200` `i16`s) and the object list (`S+410`), which ends at `E`.
pub const fn aim_frame(marks: &Marks) -> u32 {
    0x410 + 4 * aim_object_capacity(marks)
}

/// `14a6d0 (cluster: edx, scale: xmm5; point, direction, range, width,
/// capacity, out, count) -> ax`; `ret 1c`: the clusters a cone reaches.
pub const CONE_FLOOD: u32 = points::COLLISION_CONE_FLOOD.base;
/// The return addresses `1a54a0` leaves: the probe's at `E-4`, `bb430`'s
/// below its arguments.
const AIM_PROBE_RETURN: u32 = 0x001a_54aa;
const AIM_CLUSTERS_RETURN: u32 = 0x001a_55aa;
/// The cluster list's capacity (`push 200` at `0x1a5559`) and retail's
/// object list's (`push 800` at `0x1a5595`; [`aim_object_capacity`]).
const AIM_CLUSTER_CAPACITY: u32 = 0x200;
const AIM_OBJECT_CAPACITY: u32 = 0x800;
/// The candidate count that ends the walk (`cmp edi, 40` at `0x1a5694`).
const AIM_CANDIDATES_FULL: i32 = 0x40;

/// The largest of `a`, `b` and `c` as `1a54a0`'s `comiss`/`jbe` chain
/// picks it: `c` when above `b`, else `b`; then `a` when above that. An
/// unordered pair is "not above". Bits in, bits out.
fn widest(sse: &mut Sse, a: u32, b: u32, c: u32) -> u32 {
    let f = f32::from_bits;
    let m = if sse.above(f(c), f(b)) { c } else { b };
    if sse.above(f(a), f(m)) { a } else { m }
}

/// `fld dword`, `fsin` or `fcos`, `fstp dword` on an empty x87 stack under
/// the game's control word. A refusal of the x87 model is a gap; its
/// result stands.
fn x87_unary(bits: u32, op: u32, what: &str) -> u32 {
    let mut x = X87Abi { control: CONTROL_WORD, ..X87Abi::default() };
    let mut codes = [fp::ld_f32(&mut x, bits), fp::unary(&mut x, op), 0];
    let (c, st) = fp::st_f32(&x, 0);
    codes[2] = c;
    fp::store_commit(&mut x, st.status, true);
    if codes.iter().any(|&c| c & fp::status::MASK != fp::status::OK) || x.status & fp::SW_ES != 0 {
        logging::gap!((), "aim candidates 1a54a0: the x87 model refuses the {what} ({codes:x?}); its result stands");
    }
    st.value
}

/// `16bc00 (array: ecx, from: edx) -> eax`: the first used slot at or after
/// `from`, below the high water; none past it or for a negative `from`.
fn next_index<H: GuestMem>(h: &H, array: u32, from: u32) -> u32 {
    if (from as i32) < 0 {
        return NONE;
    }
    let high = h.field(array, DatumArray::HIGH_WATER);
    let bits = h.field(array, DatumArray::BITMAP);
    let mut i = from as i32;
    while i < high {
        let word = h.read_u32(bits.wrapping_add(((i >> 5) as u32).wrapping_mul(4)));
        if word & (1 << (i & 31)) != 0 {
            return i as u32;
        }
        i += 1;
    }
    NONE
}

guest_layout::layout! {
    /// [`aim_candidates`]'s stack arguments, above the return address at
    /// `E`.
    pub struct AimArgs: 0x20 {
        /// The aim parameters ([`AimParams`]).
        PARAMS params @ 0x04: u32,
        /// The cluster the aim point is in.
        CLUSTER cluster @ 0x08: u32,
        /// The aim point.
        POINT point @ 0x0c: u32,
        /// The aim direction.
        DIRECTION direction @ 0x10: u32,
        /// Handed on to every candidate call.
        A a @ 0x14: u32,
        /// The candidate list the calls fill.
        CANDIDATES candidates @ 0x18: u32,
        /// Handed on to every candidate call.
        B b @ 0x1c: u32,
    }
}

guest_layout::layout! {
    /// The aim parameters: eight floats, of which the cone takes the largest
    /// of words 1, 3 and 7 as its range and of 0, 2 and 6 as its angle.
    pub struct AimParams: 0x20 {
        /// The eight words, read in order.
        WORDS words @ 0x00: [u32; 8],
    }
}

guest_layout::layout! {
    /// The floats and counts at the bottom of [`aim_candidates`]'s frame
    /// (`S`); the cluster list follows at `S+10`.
    pub struct AimFrame: 0x10 {
        /// The cone's angle; once the objects are listed, how many there are.
        ANGLE angle @ 0x00: u32,
        /// The same word as the object count.
        COUNT count @ 0x00: u32,
        /// The cone's range.
        RANGE range @ 0x04: u32,
        /// The cone's cosine, its scale.
        COS cos @ 0x08: u32,
        /// The cone's sine, its width.
        SIN sin @ 0x0c: u32,
    }
}

/// Where the cluster list sits in [`aim_candidates`]'s frame.
const AIM_CLUSTERS: u32 = 0x10;
/// Where the object list sits in it.
const AIM_OBJECTS: u32 = 0x410;

/// `1a54a0 (params, cluster, point, direction, a, candidates, b) -> eax`;
/// `ret 1c`: the aim assist's candidate walk. The range is the largest of
/// the params' floats `1`, `3`, `7`, the angle the largest of `0`, `2`,
/// `6` (at `S+4` and `S`); either not above zero answers 0. Else the cone
/// flood `14a6d0` lists up to `200` clusters at `S+10` from `cluster`
/// (width `sin`, scale `cos` of the angle, at `S+c` and `S+8`), `bb430`
/// ([`cluster_objects`], Rust) lists both lists' objects in them at
/// `S+410` (capacity [`aim_object_capacity`], retail `800`, the count at
/// `S`), and with the in-use byte
/// held each player's unit's root parent not yet marked is marked and
/// appended (no bound, as retail). Then `1a56c0` ([`aim::candidates`],
/// Rust: the object, its children and siblings, each asked of `1a5910` and
/// `1a5c00`) runs for each listed object with the running candidate count,
/// until it answers `40` or more; `eax` is its last answer (0 with none).
/// `16bc00`, the players' slot walk, runs inline. `ecx` is the entry's: the
/// probe leaves it at `E-8`.
pub async fn aim_candidates<H: Callout>(h: &mut H, marks: &Marks, entry: u32, ecx: u32) -> u32 {
    let capacity = aim_object_capacity(marks);
    let frame = aim_frame(marks);
    let call_frame = frame + 0x10;
    let s = entry.wrapping_sub(frame);
    h.write_u32(entry.wrapping_sub(4), AIM_PROBE_RETURN);
    h.write_u32(entry.wrapping_sub(8), ecx);
    let params = h.field(entry, AimArgs::PARAMS);
    let p = h.field(params, AimParams::WORDS);
    let (range, angle, open) = {
        let mut sse = Sse::new();
        let range = widest(&mut sse, p[1], p[3], p[7]);
        let angle = widest(&mut sse, p[0], p[2], p[6]);
        let open = sse.above(f32::from_bits(range), 0.0) && sse.above(f32::from_bits(angle), 0.0);
        (range, angle, open)
    };
    h.set_field(s, AimFrame::RANGE, range);
    h.set_field(s, AimFrame::ANGLE, angle);
    if !open {
        return 0;
    }
    let sin = x87_unary(angle, unary_op::SIN, "fsin");
    h.set_field(s, AimFrame::SIN, sin);
    let cos = x87_unary(angle, unary_op::COS, "fcos");
    h.set_field(s, AimFrame::COS, cos);
    let clusters = s.wrapping_add(AIM_CLUSTERS);
    let c = GuestCall::new(CONE_FLOOD)
        .edx(h.field(entry, AimArgs::CLUSTER))
        .xmm(5, u128::from(cos))
        .args([h.field(entry, AimArgs::POINT), h.field(entry, AimArgs::DIRECTION), range, sin, AIM_CLUSTER_CAPACITY, clusters, 0])
        .reserve(call_frame);
    let count = sx16(h.call("aim candidates 14a6d0", c).await.eax);
    // `bb430`'s entry `ESP`: its five arguments and return address below
    // the frame.
    let objects = s.wrapping_add(AIM_OBJECTS);
    let walk = entry.wrapping_sub(call_frame).wrapping_sub(0x18);
    h.write_u32(walk, AIM_CLUSTERS_RETURN);
    for (k, v) in [1, count, clusters, capacity, objects].into_iter().enumerate() {
        h.write_u32(walk.wrapping_add(4 + 4 * k as u32), v);
    }
    let mut found = sx16(cluster_objects(h, marks, walk));
    h.set_field(s, AimFrame::COUNT, found);
    h.write_u8(marks.active, 1);
    let players = h.read_u32(global::PLAYERS.base);
    let mut from = 0;
    loop {
        let index = next_index(h, players, from);
        if index == NONE {
            break;
        }
        let size = h.field(players, DatumArray::ELEMENT_SIZE) as u32;
        let record = size.wrapping_mul(index).wrapping_add(h.field(players, DatumArray::DATA));
        if record == 0 {
            break;
        }
        from = index.wrapping_add(1);
        let unit = h.field(record, Player::UNIT).0;
        if unit == NONE {
            continue;
        }
        let data = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
        let mut root = unit;
        loop {
            let body = object_body(h, data, root);
            let parent = h.field(body, ObjectCore::PARENT).0;
            if parent == NONE {
                break;
            }
            root = parent;
        }
        let generation = h.read_u32(marks.generation);
        if let Some(mark) = marks::at_or_gap(marks, root, "aim candidates 1a54a0")
            && h.read_u32(mark) != generation
        {
            if found >= capacity {
                logging::gap!((), "aim candidates 1a54a0: the object list is full ({capacity:#x}); a player's root is left out");
                continue;
            }
            h.write_u32(mark, generation);
            h.write_u32(objects.wrapping_add(found.wrapping_mul(4)), root);
            found = found.wrapping_add(1);
            h.set_field(s, AimFrame::COUNT, found);
        }
    }
    h.write_u8(marks.active, 0);
    let mut candidates = 0;
    let mut i: u32 = 0;
    let stack = aim::Stack { entry, call_frame };
    while (i as i32) < (h.field(s, AimFrame::COUNT) as i32) {
        let object = h.read_u32(objects.wrapping_add(i.wrapping_mul(4)));
        let cone = aim::Cone {
            params,
            point: h.field(entry, AimArgs::POINT),
            direction: h.field(entry, AimArgs::DIRECTION),
            range: h.field(s, AimFrame::RANGE),
            width: h.field(s, AimFrame::SIN),
            scale: cos,
            a: h.field(entry, AimArgs::A),
            candidates: h.field(entry, AimArgs::CANDIDATES),
            b: h.field(entry, AimArgs::B),
        };
        candidates = aim::candidates(h, &cone, stack, object, candidates).await;
        if candidates as i32 >= AIM_CANDIDATES_FULL {
            break;
        }
        i = i.wrapping_add(1);
    }
    candidates
}

/// `14b6a0`'s frame below `E`: `sub esp, 3c`, `ebx`, `ebp`, `esi`, `edi`.
/// Its `T` is `E - BSP_SWITCH_FRAME`; every call is made there.
pub const BSP_SWITCH_FRAME: u32 = 0x4c;
/// `b9dd0 (object: eax, out: esi)`; `ret`: the object's world position.
pub const WORLD_POSITION: u32 = points::OBJECT_WORLD_POSITION.base;
/// `b75a0 (position: eax, forward: ecx, up: edx; object, a, b)`; `ret c`.
pub const SET_POSITION: u32 = points::CREATURE_PROBE_OBJECT_POSITION.base;
/// `168f40 (flags, point, a, b) -> al`; `ret 10`: the point is in the
/// world's solid (and nudged).
pub const POINT_TEST: u32 = points::COLLISION_POINT_TEST.base;
/// `df5f0 (unit: eax, out: ecx; height, radius)`; `ret 8`: the biped clearance.
/// Its typed entry answers the call (`sim_units::biped_leaves`).
pub const UNIT_PLACEMENT: u32 = points::BIPED_CLEARANCE.base;
/// `6b380 (iterator: esi) -> al`; `ret`: the next player.
pub const PLAYER_NEXT: u32 = points::PLAYER_ITERATOR_NEXT.base;
/// `1c7e70 (player: eax, bsp: edi)`; `ret`.
pub const SWITCH_PLAYER: u32 = points::PLAYERS_BSP_SWITCH_PLAYER.base;
/// `14e0f0 (player, unit, point, facing)`; `ret 10`; it saves `ebx`, `esi` and `edi`, which the
/// caller hands it as retail holds them.
pub const SWITCH_MOVE: u32 = points::PLAYERS_BSP_SWITCH_MOVE.base;
/// `152340`; `ret`.
pub const SWITCH_AFTER: u32 = points::PLAYERS_BSP_SWITCH_AFTER.base;
guest_layout::layout! {
    /// The player globals.
    pub struct PlayerGlobals: 0xac {
        /// How many players there are.
        COUNT count @ 0x00: u32,
        /// The structure switch waiting to run (a scenario switch record,
        /// none `ffff`).
        PENDING_SWITCH pending_switch @ 0xa4: u16,
        /// The player that is switching.
        SWITCHING_PLAYER switching_player @ 0xa8: u32,
    }
}

guest_layout::layout! {
    /// The scenario tags the structure switch reads.
    pub struct ScenarioSwitches: 0x1f0 {
        /// The other points (`0x44` bytes each, [`POINT_POSITION`] their
        /// position).
        OTHER_POINTS other_points @ 0x10c: u32,
        /// The switch records ([`SwitchRecord`]).
        SWITCHES switches @ 0x134: u32,
        /// The points (`0x38` bytes each, [`POINT_POSITION`] their position).
        POINTS points @ 0x1e4: u32,
    }
}

/// Bytes of a scenario point and of an other point.
const POINT_SIZE: u32 = 0x38;
const OTHER_POINT_SIZE: u32 = 0x44;
/// Where a scenario point or other point keeps its position.
const POINT_POSITION: u32 = 0x24;

guest_layout::layout! {
    /// A scenario structure switch record: where the players go.
    pub struct SwitchRecord: 0x0e {
        /// The other point the shift is taken from, when no source point.
        OTHER_POINT other_point @ 0x00: u16,
        /// The point the shift is taken from, none `ffff`.
        SOURCE source @ 0x06: u16,
        /// The point the shift is taken to, none `ffff`.
        TARGET target @ 0x08: u16,
        /// The point the other players stand at, none `ffff`.
        STAND stand @ 0x0a: u16,
        /// The point the other players face, none `ffff`.
        TOWARDS towards @ 0x0c: u16,
    }
}
/// The flags `14b6a0` hands the point test (`push 800005`).
const POINT_TEST_FLAGS: u32 = 0x0080_0005;
/// `[45dbc0]`, `1.0`: the lift on the facing point.
const LIFT: u32 = 0x0045_dbc0;
/// The loaded structure's word, `1c7e70`'s `edi`.
const LOADED_BSP: u32 = 0x0046_86c4;

fn f(v: u32) -> f32 {
    f32::from_bits(v)
}

/// The position of record `index` (sign-extended) of the scenario table
/// whose pointer is `table`, `size` bytes a record.
fn scenario_point<H: GuestMem>(h: &H, scenario: u32, table: Off<u32>, size: u32, index: u16) -> u32 {
    let at = h.field(scenario, table);
    (index as i16 as i32 as u32).wrapping_mul(size).wrapping_add(at).wrapping_add(POINT_POSITION)
}

guest_layout::layout! {
    /// The locals of [`players_bsp_switch`] and [`place_others`] at `T`, below
    /// `E`; retail reuses a slot for what the pass needs next, so some words
    /// answer to two names.
    pub struct BspFrame: 0x4c {
        /// Whether the record's point was found: the facing is then set.
        HAS_POINT has_point @ 0x13: u8,
        /// The switching player's row in the players array.
        ROW row @ 0x14: u32,
        /// The scenario.
        SCENARIO scenario @ 0x18: u32,
        /// The unit's clearance radius [`UNIT_PLACEMENT`] writes, in the
        /// scenario's slot.
        RADIUS radius @ 0x18: u32,
        /// The unit's clearance height [`UNIT_PLACEMENT`] writes.
        HEIGHT height @ 0x1c: u32,
        /// A player's world position, moved by the shift or set to the point.
        POSITION position @ 0x20: [u32; 3],
        /// The position's height.
        POSITION_Z position_z @ 0x28: u32,
        /// The point the walk tests and nudges; in the shift walk, the shift.
        POINT point @ 0x2c: [u32; 3],
        /// The point the other players face, a little above the point.
        FACING facing @ 0x3c: [u32; 3],
        /// The facing's height.
        FACING_Z facing_z @ 0x44: u32,
        /// The shift walk's players array.
        WALK_ARRAY walk_array @ 0x40: u32,
        /// The shift walk's last slot.
        WALK_INDEX walk_index @ 0x48: u32,
    }
}

guest_layout::layout! {
    /// The player iterator [`PLAYER_NEXT`] steps, in [`BspFrame`] at `+2c`.
    pub struct PlayerIterator: 0x10 {
        /// The players array.
        ARRAY array @ 0x04: u32,
        /// The player it is at, none before the first step.
        PLAYER player @ 0x08: u32,
        /// The slot it is at, none before the first step.
        INDEX index @ 0x0c: u32,
    }
}

/// Where [`PlayerIterator`] sits in [`BspFrame`].
const ITERATOR: u32 = 0x2c;

/// `14b6a0`; `ret`: the players' pass after a structure switch. With the
/// player globals' pending switch not none, its scenario record (`+8`
/// the target point, `+6` the source point or else `+0` an other point)
/// gives a shift; the walk bumps the generation, holds the in-use byte,
/// and moves each player's unit's root parent not yet marked by the shift
/// (`b9dd0`, then `b75a0`). With more than one player, the record's
/// `+a` and `+c` points (each nudged out of the solid by `168f40` until it
/// says no) and the switching player's unit (`df5f0`) place every other
/// player (`1c7e70`, `14e0f0`) through the player iterator `6b380`; the
/// pending switch becomes none. Every player's word `+2a` becomes none
/// (the slot walk `16bc00` inline), then `152340`; `eax` is its answer.
/// The locals at `T+13..T+48` are written where retail writes them.
pub async fn players_bsp_switch<H: Callout>(h: &mut H, marks: &Marks, entry: u32) -> u32 {
    let t = entry.wrapping_sub(BSP_SWITCH_FRAME);
    let call = |c: GuestCall| c.reserve(BSP_SWITCH_FRAME);
    let globals = h.read_u32(global::PLAYER_GLOBALS.base);
    let pending = h.field(globals, PlayerGlobals::PENDING_SWITCH);
    if pending != 0xffff {
        let players = h.read_u32(global::PLAYERS.base);
        // The players word retail keeps in `ebx` (`14b6b5`), read again after each unit the shift moved or found
        // marked (`14b792`); the placement hands it on to `14e0f0`.
        let mut held_players = players;
        let player = h.field(globals, PlayerGlobals::SWITCHING_PLAYER);
        let scenario = h.read_u32(global::SCENARIO.base);
        let record = sx16(u32::from(pending))
            .wrapping_mul(SwitchRecord::SIZE)
            .wrapping_add(h.field(scenario, ScenarioSwitches::SWITCHES));
        let row = (player & 0xffff).wrapping_mul(Player::SIZE).wrapping_add(h.field(players, DatumArray::DATA));
        h.set_field(t, BspFrame::SCENARIO, scenario);
        h.set_field(t, BspFrame::ROW, row);
        let target = h.field(record, SwitchRecord::TARGET);
        if target != 0xffff {
            let to = scenario_point(h, scenario, ScenarioSwitches::POINTS, POINT_SIZE, target);
            let source = h.field(record, SwitchRecord::SOURCE);
            let from = if source != 0xffff {
                scenario_point(h, scenario, ScenarioSwitches::POINTS, POINT_SIZE, source)
            } else {
                scenario_point(h, scenario, ScenarioSwitches::OTHER_POINTS, OTHER_POINT_SIZE, h.field(record, SwitchRecord::OTHER_POINT))
            };
            let shift: [u32; 3] = {
                let mut sse = Sse::new();
                std::array::from_fn(|k| {
                    let k = 4 * k as u32;
                    sse.sub(f(h.read_u32(to.wrapping_add(k))), f(h.read_u32(from.wrapping_add(k)))).to_bits()
                })
            };
            let generation = h.read_u32(marks.generation).wrapping_add(1);
            for (k, v) in shift.into_iter().enumerate() {
                h.write_u32(BspFrame::POINT.at(t).wrapping_add(4 * k as u32), v);
            }
            h.write_u32(marks.generation, generation);
            h.write_u8(marks.active, 1);
            h.set_field(t, BspFrame::WALK_ARRAY, players);
            h.set_field(t, BspFrame::WALK_INDEX, NONE);
            loop {
                let array = h.field(t, BspFrame::WALK_ARRAY);
                let index = next_index(h, array, h.field(t, BspFrame::WALK_INDEX).wrapping_add(1));
                if index == NONE {
                    break;
                }
                let size = h.field(array, DatumArray::ELEMENT_SIZE) as u32;
                let prow = size.wrapping_mul(index).wrapping_add(h.field(array, DatumArray::DATA));
                h.set_field(t, BspFrame::WALK_INDEX, index);
                if prow == 0 {
                    break;
                }
                let unit = h.field(prow, Player::UNIT).0;
                if unit == NONE {
                    continue;
                }
                let data = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
                let mut root = unit;
                loop {
                    let body = object_body(h, data, root);
                    let parent = h.field(body, ObjectCore::PARENT).0;
                    if parent == NONE {
                        break;
                    }
                    root = parent;
                }
                let generation = h.read_u32(marks.generation);
                let Some(mark) = marks::at_or_gap(marks, root, "players bsp switch 14b6a0") else {
                    continue;
                };
                if h.read_u32(mark) == generation {
                    held_players = h.read_u32(global::PLAYERS.base);
                    continue;
                }
                h.write_u32(mark, generation);
                let position = BspFrame::POSITION.at(t);
                h.call("players bsp switch b9dd0", call(GuestCall::new(WORLD_POSITION).eax(root).esi(position))).await;
                {
                    let mut sse = Sse::new();
                    for (k, d) in shift.into_iter().enumerate() {
                        let p = position.wrapping_add(4 * k as u32);
                        let v = sse.add(f(h.read_u32(p)), f(d)).to_bits();
                        h.write_u32(p, v);
                    }
                }
                let c = GuestCall::new(SET_POSITION).eax(position).ecx(0).edx(0).args([root, 0, 0]);
                h.call("players bsp switch b75a0", call(c)).await;
                held_players = h.read_u32(global::PLAYERS.base);
            }
            h.write_u8(marks.active, 0);
        }
        if h.field(h.read_u32(global::PLAYER_GLOBALS.base), PlayerGlobals::COUNT) as i32 > 1 {
            place_others(h, t, scenario, record, row, held_players).await;
        }
        let globals = h.read_u32(global::PLAYER_GLOBALS.base);
        h.set_field(globals, PlayerGlobals::PENDING_SWITCH, 0xffff);
    }
    let players = h.read_u32(global::PLAYERS.base);
    let mut index = 0;
    loop {
        index = next_index(h, players, index);
        if index == NONE {
            break;
        }
        let size = h.field(players, DatumArray::ELEMENT_SIZE) as u32;
        let prow = size.wrapping_mul(index).wrapping_add(h.field(players, DatumArray::DATA));
        if prow == 0 {
            break;
        }
        h.set_field(prow, PlayerRow::CLEARED, 0xffff);
        index = index.wrapping_add(1);
    }
    h.call("players bsp switch 152340", call(GuestCall::new(SWITCH_AFTER))).await.eax
}

/// `168f40 (800005, T+2c, -1, -1)` until it answers `al` 0.
async fn nudge<H: Callout>(h: &mut H, t: u32) {
    loop {
        let c = GuestCall::new(POINT_TEST).args([POINT_TEST_FLAGS, BspFrame::POINT.at(t), NONE, NONE]).reserve(BSP_SWITCH_FRAME);
        if h.call("players bsp switch 168f40", c).await.eax & 0xff == 0 {
            break;
        }
    }
}

/// Three words from `from` to `to`, one at a time.
fn copy_point<H: GuestMem>(h: &mut H, from: u32, to: u32) {
    for k in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * k));
        h.write_u32(to.wrapping_add(4 * k), v);
    }
}

/// `6b380 (esi T+2c)`: whether the iterator gave a player.
async fn player_next<H: Callout>(h: &mut H, t: u32) -> bool {
    let c = GuestCall::new(PLAYER_NEXT).esi(t.wrapping_add(ITERATOR)).reserve(BSP_SWITCH_FRAME);
    h.call("players bsp switch 6b380", c).await.eax & 0xff != 0
}

/// `14b890..14ba4c`: the other players' placement, with more than one
/// player. `record` is the switch record, `row` the switching player's, `held_players` the players word the pass
/// holds in `ebx`.
async fn place_others<H: Callout>(h: &mut H, t: u32, scenario: u32, record: u32, row: u32, held_players: u32) {
    let mut facing = false;
    h.set_field(t, BspFrame::HAS_POINT, 0);
    let point = h.field(record, SwitchRecord::STAND);
    if point != 0xffff {
        let from = scenario_point(h, scenario, ScenarioSwitches::POINTS, POINT_SIZE, point);
        copy_point(h, from, BspFrame::POINT.at(t));
        nudge(h, t).await;
        copy_point(h, BspFrame::POINT.at(t), BspFrame::POSITION.at(t));
        h.set_field(t, BspFrame::HAS_POINT, 1);
    }
    let towards = h.field(record, SwitchRecord::TOWARDS);
    if towards != 0xffff {
        let from = scenario_point(h, scenario, ScenarioSwitches::POINTS, POINT_SIZE, towards);
        copy_point(h, from, BspFrame::POINT.at(t));
        nudge(h, t).await;
        let [x, y, z] = h.field(t, BspFrame::POINT);
        h.set_field(t, BspFrame::FACING_Z, z);
        let lifted = Sse::new().add(f(z), f(h.read_u32(LIFT))).to_bits();
        facing = true;
        h.set_field(t, BspFrame::FACING, [x, y, lifted]);
    }
    let unit = h.field(row, Player::UNIT).0;
    let c = GuestCall::new(UNIT_PLACEMENT).eax(unit).ecx(BspFrame::POINT.at(t)).args([BspFrame::HEIGHT.at(t), BspFrame::RADIUS.at(t)]).reserve(BSP_SWITCH_FRAME);
    h.call("players bsp switch df5f0", c).await;
    if h.field(t, BspFrame::HAS_POINT) != 0 {
        let z = Sse::new().add(f(h.field(t, BspFrame::POSITION_Z)), f(h.field(t, BspFrame::RADIUS))).to_bits();
        h.set_field(t, BspFrame::POSITION_Z, z);
    } else {
        let c = GuestCall::new(POINT_TEST).args([POINT_TEST_FLAGS, BspFrame::POINT.at(t), NONE, NONE]).reserve(BSP_SWITCH_FRAME);
        if h.call("players bsp switch 168f40", c).await.eax & 0xff != 0 {
            return;
        }
        copy_point(h, BspFrame::POINT.at(t), BspFrame::POSITION.at(t));
    }
    let players = h.read_u32(global::PLAYERS.base);
    let iterator = t.wrapping_add(ITERATOR);
    h.set_field(iterator, PlayerIterator::ARRAY, players);
    h.set_field(iterator, PlayerIterator::INDEX, NONE);
    h.set_field(iterator, PlayerIterator::PLAYER, NONE);
    if !player_next(h, t).await {
        return;
    }
    loop {
        let globals = h.read_u32(global::PLAYER_GLOBALS.base);
        let player = h.field(iterator, PlayerIterator::PLAYER);
        if player != h.field(globals, PlayerGlobals::SWITCHING_PLAYER) {
            let bsp = h.read_u32(LOADED_BSP);
            let c = GuestCall::new(SWITCH_PLAYER).eax(player).edi(bsp).reserve(BSP_SWITCH_FRAME);
            h.call("players bsp switch 1c7e70", c).await;
            let facing_at = if facing { BspFrame::FACING.at(t) } else { 0 };
            let unit = h.field(h.field(t, BspFrame::ROW), Player::UNIT).0;
            // `14ba3a` holds the player in `esi`, the structure word in `edi` (kept over `1c7e70`) and the players
            // word with the facing flag in its low byte (`xor bl, bl`, `mov bl, 1`) in `ebx`; `14e0f0` saves all three.
            let ebx = (held_players & !0xff) | u32::from(facing);
            let c = GuestCall::new(SWITCH_MOVE)
                .args([player, unit, BspFrame::POSITION.at(t), facing_at])
                .ebx(ebx)
                .esi(player)
                .edi(bsp)
                .reserve(BSP_SWITCH_FRAME);
            h.call("players bsp switch 14e0f0", c).await;
        }
        if !player_next(h, t).await {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;
    use crate::lights::block_on;
    use crate::limits::ObjectLimits;
    use guest_layout::entry::Regs;
    use guest_layout::object::ObjectType;

    use crate::fields::kind_part;
    use crate::unit_part::UnitPart;

    const ENTRY: u32 = 0x0007_0800;
    const TABLE_A: u32 = 0x0060_0000;
    const ARRAY_A: u32 = 0x0060_1000;
    const TABLE_B: u32 = 0x0060_2000;
    const ARRAY_B: u32 = 0x0060_3000;
    const CLUSTERS: u32 = 0x0060_4000;
    const OUT: u32 = 0x0060_5000;
    const RECORD: u32 = 0x20;
    /// A relocated array for 4,096 slots, away from retail's words.
    const MOVED: u32 = 0x0080_0000;
    /// `[0x4e0300]` and the structure globals after it.
    const OBJECTS_GLOBALS: std::ops::Range<u32> = 0x004e_0300..0x004e_0340;

    fn raised() -> Marks {
        let m = Marks::sized(MOVED, &ObjectLimits::scaled(0x1000, 0x20_0000));
        assert_eq!(marks::check(&m), Ok(()));
        m
    }

    /// One list of one reference per handle, all in cluster 0.
    fn list(m: &mut Mem, heads: u32, table: u32, at: u32, array: u32, handles: &[u32]) {
        m.write_u32(heads, table);
        m.write_u32(at, array);
        let data = array + 0x100;
        m.write_u32(array + DatumArray::ELEMENT_SIZE.offset, RECORD);
        m.write_u32(array + DatumArray::DATA.offset, data);
        m.write_u32(table, if handles.is_empty() { NONE } else { 0x7700_0000 });
        for (i, &h) in handles.iter().enumerate() {
            let rec = data + i as u32 * RECORD;
            m.write_u32(rec + 4, h);
            let next = if i + 1 < handles.len() { 0x7700_0000 | (i as u32 + 1) } else { NONE };
            m.write_u32(rec + 8, next);
        }
    }

    /// The bytes of `0x4e0300..0x4e0340` as `m` holds them (none: never written).
    fn globals(m: &Mem) -> Vec<Option<u8>> {
        OBJECTS_GLOBALS.map(|at| m.bytes.get(&at).copied()).collect()
    }

    /// `bb430` over cluster 0's two lists: `(lists, count 1, clusters,
    /// capacity, out)`.
    fn cluster_objects_world(a: &[u32], b: &[u32], lists: u32, capacity: u32) -> Mem {
        let mut m = Mem::new();
        list(&mut m, HEADS_COLLIDEABLE, TABLE_A, LIST_COLLIDEABLE, ARRAY_A, a);
        list(&mut m, HEADS_OTHER, TABLE_B, LIST_OTHER, ARRAY_B, b);
        m.write_u16(CLUSTERS, 0);
        for (k, v) in [lists, 1, CLUSTERS, capacity, OUT].into_iter().enumerate() {
            m.write_u32(ENTRY + 4 + 4 * k as u32, v);
        }
        m
    }

    #[test]
    fn cluster_objects_lists_each_object_once_and_marks_it() {
        let marks = Marks::RETAIL;
        let mut m = cluster_objects_world(&[0xe200_0001, 0xe200_0002], &[0xe200_0002, 0xe200_0003], 3, 16);
        m.write_u32(marks.generation, 41);
        m.write_u32(marks.at(3).unwrap(), 42);
        let eax = cluster_objects(&mut m, &marks, ENTRY);
        assert_eq!(eax & 0xffff, 2, "slot 2 is listed once, slot 3 was marked");
        assert_eq!(eax & !0xffff, ARRAY_A & !0xffff, "above ax, the collideable array");
        assert_eq!((m.read_u32(OUT), m.read_u32(OUT + 4)), (0xe200_0001, 0xe200_0002));
        assert_eq!(m.read_u32(marks.generation), 42);
        assert_eq!(m.read_u8(marks.active), 0);
        for slot in 1..=3 {
            assert_eq!(m.read_u32(marks.at(slot).unwrap()), 42, "slot {slot}");
        }
    }

    #[test]
    fn a_full_out_marks_the_object_it_could_not_add() {
        let marks = Marks::RETAIL;
        let mut m = cluster_objects_world(&[0xe200_0001, 0xe200_0002], &[], 0, 1);
        let eax = cluster_objects(&mut m, &marks, ENTRY);
        assert_eq!(eax & 0xffff, 1);
        assert_eq!(m.read_u32(ENTRY + 4), NONE, "a zero lists becomes none in its slot");
        assert_eq!(m.read_u32(marks.at(2).unwrap()), 1, "marked though out was full");
        assert_eq!(m.read_u32(OUT + 4), 0);
    }

    #[test]
    fn past_2048_slots_cluster_objects_marks_the_relocated_array() {
        let marks = raised();
        let high = 0xe200_0900;
        let top = 0xe200_0fff;
        let mut m = cluster_objects_world(&[high, 0xe200_0005], &[top, high], 3, 16);
        let before = globals(&m);
        let eax = cluster_objects(&mut m, &marks, ENTRY);
        assert_eq!(eax & 0xffff, 3);
        assert_eq!((m.read_u32(OUT), m.read_u32(OUT + 4), m.read_u32(OUT + 8)), (high, 0xe200_0005, top));
        assert_eq!(m.read_u32(MOVED + 4 * 0x900), 1);
        assert_eq!(m.read_u32(MOVED + 4 * 0xfff), 1);
        assert_eq!(m.read_u32(MOVED + 4 * 5), 1);
        assert_eq!(m.read_u32(Marks::RETAIL.base + 4 * 5), 0, "retail's array is not the one in use");
        assert_eq!(globals(&m), before, "0x4e0300..0x4e0340");
    }

    #[test]
    fn a_slot_past_the_marks_is_skipped_and_writes_nothing() {
        let marks = Marks::RETAIL;
        let mut m = cluster_objects_world(&[0xe200_0800, 0xe200_0001], &[], 1, 16);
        let before = globals(&m);
        // Slot 0x800 is past the marks: a gap, carried on from.
        let eax = logging::gap::carry_on(|| cluster_objects(&mut m, &marks, ENTRY));
        assert_eq!(eax & 0xffff, 1);
        assert_eq!(m.read_u32(OUT), 0xe200_0001);
        assert_eq!(globals(&m), before, "nothing past retail's slots");
    }

    #[test]
    fn mark_object_answers_whether_it_marked() {
        for marks in [Marks::RETAIL, raised()] {
            let mut m = Mem::new();
            m.write_u32(marks.generation, 7);
            let object = 0xe200_07ff;
            assert_eq!(mark_object(&mut m, &marks, object), 0x0700 | 1);
            assert_eq!(mark_object(&mut m, &marks, object), 0x0700);
            assert_eq!(m.read_u32(marks.at(object).unwrap()), 7);
        }
        let marks = raised();
        let mut m = Mem::new();
        m.write_u32(marks.generation, 9);
        let before = globals(&m);
        assert_eq!(mark_object(&mut m, &marks, 0xe200_0abc), 0x0a00 | 1);
        assert_eq!(m.read_u32(MOVED + 4 * 0xabc), 9);
        let past = logging::gap::carry_on(|| mark_object(&mut m, &Marks::RETAIL, 0xe200_0abc));
        assert_eq!(past, 0x0a00, "past retail's marks: not marked, a gap");
        assert_eq!(globals(&m), before, "0x4e0300..0x4e0340");
    }

    struct Host {
        mem: Mem,
        calls: Vec<GuestCall>,
        found: u32,
        aim: AimScript,
    }

    /// How the fake answers the candidate walk's two callees.
    #[derive(Default)]
    struct AimScript {
        /// Objects `1a5910` refuses; it accepts any other.
        refused: Vec<u32>,
        /// The object `1a5c00` answers `0x40` for; it adds one candidate for any other.
        fills: Option<u32>,
    }

    crate::damage::guest::fake::delegate_guest_mem!(Host, mem);

    impl Callout for Host {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            let eax = match c.target {
                MARKER_TRANSFORMS => self.found,
                // One cluster, 0, at `out`.
                CONE_FLOOD => {
                    self.mem.write_u16(c.args[5], 0);
                    1
                }
                // The origin, at `esi`.
                WORLD_POSITION => {
                    for k in 0..3 {
                        self.mem.write_u32(c.esi.unwrap_or_default() + 4 * k, 0);
                    }
                    0x5151_9dd0
                }
                // `al` and the out byte, whatever `eax` holds above.
                SHOULD_AIM_AT => {
                    let seen = u32::from(!self.aim.refused.contains(&c.args[0]));
                    self.mem.write_u8(c.args[3], seen as u8);
                    0x5100 | seen
                }
                // One more candidate per object, or a full list.
                COMPUTE_TARGETS if self.aim.fills == Some(c.args[1]) => 0x40,
                COMPUTE_TARGETS => c.args[5] + 1,
                t => 0x5151_0000 | (t & 0xffff),
            };
            self.calls.push(c);
            Regs { eax, ..Regs::default() }
        }
    }

    /// An object at slot 1 whose children are `children`, each with its
    /// `+18` node; the marker record names node 3.
    fn marker_world(marks: &Marks, children: &[(u32, u8)]) -> Host {
        let mut m = Mem::new();
        let headers = 0x0061_0000;
        m.write_u32(points::OBJECTS.base, 0x0062_0000);
        m.write_u32(0x0062_0000 + DatumArray::DATA.offset, headers);
        let body = |slot: u32| 0x0100_0000 + slot * 0x100;
        for slot in [1].into_iter().chain(children.iter().map(|&(h, _)| h & 0xffff)) {
            m.write_u32(headers + slot * 12 + 8, body(slot));
        }
        m.write_u32(body(1) + 0x10, children.first().map_or(NONE, |&(h, _)| h));
        for (i, &(h, node)) in children.iter().enumerate() {
            let next = children.get(i + 1).map_or(NONE, |&(n, _)| n);
            m.write_u32(body(h & 0xffff) + 0xc, next);
            m.write_u8(body(h & 0xffff) + 0x18, node);
        }
        m.write_u16(ENTRY - 0x70, 3);
        m.write_u32(ENTRY + 4, 0xaaaa);
        m.write_u32(ENTRY + 8, 0xbbbb);
        m.write_u32(marks.generation, 20);
        Host { mem: m, calls: Vec::new(), found: 1, aim: AimScript::default() }
    }

    #[test]
    fn marker_children_moves_each_child_on_the_marker_once() {
        for marks in [Marks::RETAIL, raised()] {
            let kids = [(0xe200_0002, 3), (0xe200_0004, 5), (0xe200_0006, 3)];
            let mut h = marker_world(&marks, &kids);
            let regs = MarkerRegs { object: 0xe200_0001, name: 0x1234, ecx: 0x0000_77ff };
            let eax = block_on(marker_children(&mut h, &marks, ENTRY, regs));
            let targets: Vec<u32> = h.calls.iter().map(|c| c.target).collect();
            assert_eq!(targets, [MARKER_TRANSFORMS, DETACH, ATTACH, DETACH, ATTACH]);
            let marker = &h.calls[0];
            assert_eq!((marker.ecx, marker.ebx, marker.args.clone()), (Some(0x7700), Some(ENTRY - 0x70), vec![0xe200_0001, 0x1234, 1]));
            assert_eq!(marker.esp(ENTRY), ENTRY - 0x78 - 0xc - 4);
            assert_eq!((h.calls[1].ebx, h.calls[1].esp(ENTRY)), (Some(0xe200_0002), ENTRY - 0x7c - 4));
            assert_eq!((h.calls[2].eax, h.calls[2].args.clone()), (Some(0xbbbb), vec![0xe200_0001, 0xaaaa, 0xe200_0002]));
            assert_eq!(h.calls[2].esp(ENTRY), ENTRY - 0x7c - 0xc - 4);
            assert_eq!(h.calls[3].ebx, Some(0xe200_0006));
            assert_eq!(eax, 0x5151_0000 | (ATTACH & 0xffff), "the last child took the call: b8ee0's eax");
            assert_eq!(h.mem.read_u32(marks.generation), 21);
            assert_eq!(h.mem.read_u8(marks.active), 0);
            for (k, _) in kids {
                assert_eq!(h.mem.read_u32(marks.at(k).unwrap()), 21);
            }
        }
    }

    #[test]
    fn past_2048_slots_marker_children_marks_the_relocated_array() {
        let marks = raised();
        let kids = [(0xe200_0901, 3), (0xe200_0ffe, 3)];
        let mut h = marker_world(&marks, &kids);
        let before = globals(&h.mem);
        let regs = MarkerRegs { object: 0xe200_0001, name: 0x1234, ecx: 0 };
        block_on(marker_children(&mut h, &marks, ENTRY, regs));
        assert_eq!(h.calls.iter().filter(|c| c.target == ATTACH).count(), 2);
        assert_eq!(h.mem.read_u32(MOVED + 4 * 0x901), 21);
        assert_eq!(h.mem.read_u32(MOVED + 4 * 0xffe), 21);
        assert_eq!(globals(&h.mem), before, "0x4e0300..0x4e0340");
    }

    #[test]
    fn marker_children_stops_without_its_marker() {
        let marks = Marks::RETAIL;
        let mut none = marker_world(&marks, &[(0xe200_0002, 3)]);
        let regs = MarkerRegs { object: NONE, name: 0x1234, ecx: 0 };
        assert_eq!(block_on(marker_children(&mut none, &marks, ENTRY, regs)), 0x1234);
        assert!(none.calls.is_empty());
        let mut missing = marker_world(&marks, &[(0xe200_0002, 3)]);
        missing.found = 0x0001_0000;
        let regs = MarkerRegs { object: 0xe200_0001, name: 0x1234, ecx: 0 };
        assert_eq!(block_on(marker_children(&mut missing, &marks, ENTRY, regs)), 0x0001_0000);
        assert_eq!(missing.calls.len(), 1);
        assert_eq!(missing.mem.read_u32(marks.generation), 20, "no walk without the marker");
    }

    const AIM_HEADERS: u32 = 0x0061_0000;
    const AIM_OBJECTS: u32 = 0x0062_0000;
    const AIM_POINT: u32 = 0x0063_1000;
    const AIM_DIRECTION: u32 = 0x0063_1010;

    fn aim_body(slot: u32) -> u32 {
        0x0100_0000 + slot * 0x100
    }

    fn aim_handle(slot: u32) -> u32 {
        0xe200_0000 | slot
    }

    /// The object at `slot`: a header of `kind` and a body with no links
    /// whose sphere, radius 1, is centred 5 along the aim direction.
    fn aim_object(m: &mut Mem, slot: u32, kind: u8) {
        let body = aim_body(slot);
        m.write_u32(points::OBJECTS.base, AIM_OBJECTS);
        m.write_u32(AIM_OBJECTS + DatumArray::DATA.offset, AIM_HEADERS);
        m.write_u8(AIM_HEADERS + slot * 12 + 3, kind);
        m.write_u32(AIM_HEADERS + slot * 12 + 8, body);
        for link in [ObjectCore::NEXT_SIBLING, ObjectCore::FIRST_CHILD, ObjectCore::PARENT] {
            m.write_u32(link.at(body), NONE);
        }
        m.write_u32(ObjectCore::BOUND_CENTER.at(body), 5.0f32.to_bits());
        m.write_u32(ObjectCore::BOUND_RADIUS.at(body), 1.0f32.to_bits());
    }

    /// `child` is `parent`'s first child, or its next sibling.
    fn aim_link(m: &mut Mem, from: u32, link: Off<guest_layout::Datum>, to: u32) {
        m.write_u32(link.at(aim_body(from)), aim_handle(to));
    }

    /// The aim point (the origin) and the direction (`+x`).
    fn aim_cone(m: &mut Mem) {
        m.write_u32(ENTRY + 0xc, AIM_POINT);
        m.write_u32(ENTRY + 0x10, AIM_DIRECTION);
        m.write_u32(AIM_DIRECTION, 1.0f32.to_bits());
    }

    /// The cone of the walk's tests: range 10, width 0.5, scale 1.
    fn walk_cone() -> aim::Cone {
        aim::Cone {
            params: 0x7001,
            point: AIM_POINT,
            direction: AIM_DIRECTION,
            range: 10.0f32.to_bits(),
            width: 0.5f32.to_bits(),
            scale: 1.0f32.to_bits(),
            a: 0xa,
            candidates: 0xc,
            b: 0xb,
        }
    }

    /// `1a56c0`'s frames below a `1a54a0` entered at `ENTRY` with a `0x20` call frame.
    const WALK_STACK: aim::Stack = aim::Stack { entry: ENTRY, call_frame: 0x20 };
    /// The outermost level's `E`: its eleven arguments and return address below the call frame.
    const WALK_E: u32 = ENTRY - 0x20 - 0x2c - 4;
    /// A nested level is this far below its parent.
    const NEST: u32 = 0x14 + 0x2c + 4;

    fn walk(h: &mut Host, object: u32, count: u32) -> u32 {
        block_on(aim::candidates(h, &walk_cone(), WALK_STACK, object, count))
    }

    fn walked(h: &Host, target: u32) -> Vec<&GuestCall> {
        h.calls.iter().filter(|c| c.target == target).collect()
    }

    /// Slot 1 holds slot 2 (then 3 after it), which holds slot 4.
    fn family() -> Host {
        let mut h = Host { mem: Mem::new(), calls: Vec::new(), found: 0, aim: AimScript::default() };
        aim_cone(&mut h.mem);
        for slot in 1..=4 {
            aim_object(&mut h.mem, slot, ObjectType::Biped as u8);
        }
        aim_link(&mut h.mem, 1, ObjectCore::FIRST_CHILD, 2);
        aim_link(&mut h.mem, 2, ObjectCore::FIRST_CHILD, 4);
        aim_link(&mut h.mem, 2, ObjectCore::NEXT_SIBLING, 3);
        h
    }

    #[test]
    fn the_walk_visits_an_object_then_its_children_then_its_siblings_at_retails_frames() {
        let mut h = family();
        // A negative count: the walk compares it signed, and keeps its high bytes under the out byte.
        let count = walk(&mut h, aim_handle(1), 0xffff_ff10);
        assert_eq!(count, 0xffff_ff14, "one candidate per object");
        let should = walked(&h, SHOULD_AIM_AT);
        let order: Vec<u32> = should.iter().map(|c| c.args[0]).collect();
        assert_eq!(order, [1, 2, 4, 3].map(aim_handle), "depth first: the child before the sibling");
        for (call, depth) in should.into_iter().zip([0, 1, 2, 1]) {
            let e = WALK_E - NEST * depth;
            assert_eq!(call.args[1..], [0xa, 0xc, e + 0x28], "a, candidates and the out byte in the level's count word");
            assert_eq!(call.esp(ENTRY), e - 0x28, "depth {depth}: below five saved words, four arguments and the return");
            // The registers `1a5910` reads: `eax` the `a` argument, `ecx` the out pointer, `esi` the direction.
            assert_eq!(
                (call.eax, call.ebx, call.ecx, call.edx, call.esi, call.edi),
                (Some(0xa), None, Some(e + 0x28), None, Some(AIM_DIRECTION), None)
            );
        }
        let computed = walked(&h, COMPUTE_TARGETS);
        for (call, (depth, slot, before)) in computed.into_iter().zip([(0, 1, 0xffff_ff10), (1, 2, 0xffff_ff11), (2, 4, 0xffff_ff12), (1, 3, 0xffff_ff13)]) {
            let e = WALK_E - NEST * depth;
            // The word at `E+28` is the count the level was entered with, its low byte `1a5910`'s answer.
            assert_eq!((call.eax, call.ebx, call.ecx, call.edx, call.esi, call.edi), (None, None, None, None, None, None), "slot {slot}: no register is an input");
            assert_eq!(call.args, [0x7001, aim_handle(slot), 0xffff_ff01, AIM_POINT, AIM_DIRECTION, before, 0xb], "slot {slot}");
            assert_eq!(call.esp(ENTRY), e - 0x14 - 0x1c - 4, "slot {slot}: seven arguments below the saved words");
        }
        for depth in 0..3 {
            let e = WALK_E - NEST * depth;
            assert_eq!([e, e + 4, e + 8, e - 4].map(|at| h.mem.read_u32(at)), [0; 4], "depth {depth}: the return address, arguments and saved words are not written");
        }
    }

    #[test]
    fn a_full_count_ends_every_level_at_once() {
        let mut h = family();
        h.aim.fills = Some(aim_handle(2));
        assert_eq!(walk(&mut h, aim_handle(1), 0), 0x40);
        let order: Vec<u32> = walked(&h, SHOULD_AIM_AT).iter().map(|c| c.args[0]).collect();
        assert_eq!(order, [1, 2].map(aim_handle), "no child, sibling or later object after the fill");
        assert_eq!(walked(&h, COMPUTE_TARGETS).len(), 2);
    }

    #[test]
    fn an_object_out_of_reach_is_skipped_before_the_guest_is_asked() {
        let mut h = Host { mem: Mem::new(), calls: Vec::new(), found: 0, aim: AimScript::default() };
        aim_cone(&mut h.mem);
        let kinds = [
            ObjectType::Weapon as u8,
            ObjectType::Biped as u8,
            ObjectType::Biped as u8,
            ObjectType::Vehicle as u8,
            ObjectType::Machine as u8,
            ObjectType::Biped as u8,
            ObjectType::Biped as u8,
            ObjectType::Biped as u8,
            ObjectType::Biped as u8,
            ObjectType::Biped as u8,
        ];
        for (slot, kind) in (1..).zip(kinds) {
            aim_object(&mut h.mem, slot, kind);
            if slot > 1 {
                aim_link(&mut h.mem, slot - 1, ObjectCore::NEXT_SIBLING, slot);
            }
        }
        let m = &mut h.mem;
        // 1: not a kind the walk considers. 2: marked for deletion. 3: body flag 0. 4: a vehicle as
        // camouflaged as it goes; 5: a machine at the same level, which is not a unit's to be tested.
        m.write_u8(AIM_HEADERS + 2 * 12 + 2, 0x10);
        m.write_u8(ObjectCore::BODY_FLAGS.at(aim_body(3)), 1);
        for slot in [4, 5] {
            m.write_u32(UnitPart::CAMO_LEVEL.at(kind_part(aim_body(slot))), 1.0f32.to_bits());
        }
        // 6: behind the point. 7: beyond the range. 8: a position that is not a number.
        m.write_u32(ObjectCore::BOUND_CENTER.at(aim_body(6)), (-5.0f32).to_bits());
        m.write_u32(ObjectCore::BOUND_CENTER.at(aim_body(7)), 50.0f32.to_bits());
        m.write_u32(ObjectCore::BOUND_CENTER.at(aim_body(8)), 0x7fc0_0000);
        // 9: in the cone, but not the guest's to aim at. 10: in the cone.
        h.aim.refused = vec![aim_handle(9)];
        assert_eq!(walk(&mut h, aim_handle(1), 3), 5, "the machine and the last biped each add one");
        let asked: Vec<u32> = walked(&h, SHOULD_AIM_AT).iter().map(|c| c.args[0]).collect();
        assert_eq!(asked, [5, 9, 10].map(aim_handle));
        let computed: Vec<u32> = walked(&h, COMPUTE_TARGETS).iter().map(|c| c.args[1]).collect();
        assert_eq!(computed, [5, 10].map(aim_handle), "a refusal adds nothing");
        assert_eq!(h.mem.read_u8(WALK_E + 0x28), 1, "the out byte is the last answer");
    }

    #[test]
    fn a_rejected_object_writes_no_guest_stack() {
        let mut h = family();
        h.mem.write_u8(AIM_HEADERS + 12 + 2, 0x10);
        h.mem.write_u32(WALK_E + 0x28, 0x1234_56ff);
        assert_eq!(walk(&mut h, aim_handle(1), 7), 7, "no candidate, the count it came in with");
        assert!(h.calls.is_empty());
        assert_eq!(h.mem.read_u32(WALK_E + 0x28), 0x1234_56ff, "the flag word is written only for an object the guest is asked about");
    }

    #[test]
    fn past_2048_slots_aim_candidates_marks_the_relocated_array() {
        let marks = raised();
        let mut h = Host { mem: Mem::new(), calls: Vec::new(), found: 0, aim: AimScript::default() };
        let m = &mut h.mem;
        let params = 0x0063_0000;
        for k in 0..8 {
            m.write_u32(params + 4 * k, [1, 3, 7].contains(&k).then_some(10.0f32).unwrap_or(1.0).to_bits());
        }
        m.write_u32(ENTRY + 4, params);
        m.write_u32(ENTRY + 8, 0x0001_0003);
        let high = 0xe200_0900;
        list(m, HEADS_COLLIDEABLE, TABLE_A, LIST_COLLIDEABLE, ARRAY_A, &[high, 0xe200_0005]);
        // One player, its unit at slot `a00` on a parent at slot `b00`.
        let (players, rows, bits) = (0x0064_0000, 0x0064_0100, 0x0064_0200);
        m.write_u32(global::PLAYERS.base, players);
        m.write_u32(players + DatumArray::ELEMENT_SIZE.offset, 0x30);
        m.write_u32(players + DatumArray::DATA.offset, rows);
        m.write_u32(players + DatumArray::HIGH_WATER.offset, 1);
        m.write_u32(players + DatumArray::BITMAP.offset, bits);
        m.write_u32(bits, 1);
        m.write_u32(rows + Player::UNIT.offset, 0xe200_0a00);
        for slot in [0x900, 5, 0xa00, 0xb00] {
            aim_object(m, slot, ObjectType::Biped as u8);
        }
        m.write_u32(ObjectCore::PARENT.at(aim_body(0xa00)), 0xe200_0b00);
        aim_cone(m);
        let before = globals(&h.mem);
        let eax = block_on(aim_candidates(&mut h, &marks, ENTRY, 0x1234));
        assert_eq!(eax, 3, "the two listed objects and the player's root");
        let objects: Vec<u32> = h.calls.iter().filter(|c| c.target == SHOULD_AIM_AT).map(|c| c.args[0]).collect();
        assert_eq!(objects, [high, 0xe200_0005, 0xe200_0b00]);
        let flood = &h.calls[0];
        assert_eq!((flood.target, flood.edx, flood.esp(ENTRY)), (CONE_FLOOD, Some(0x0001_0003), ENTRY - 0x4420 - 0x1c - 4));
        assert_eq!((aim_object_capacity(&marks), aim_frame(&marks)), (0x1000, 0x4410), "a list of 4,096 below a larger frame");
        assert_eq!((AIM_CANDIDATES_FRAME, AIM_CANDIDATES_CALL_FRAME), (0x2410, 0x2420), "retail's");
        for slot in [0x900, 5, 0xb00] {
            assert_eq!(h.mem.read_u32(MOVED + 4 * slot), 1, "slot {slot:#x}");
        }
        assert_eq!(h.mem.read_u32(MOVED + 4 * 0xa00), 0, "the unit is not marked, its root is");
        assert_eq!(h.mem.read_u32(Marks::RETAIL.base + 4 * 5), 0, "retail's array is not the one in use");
        assert_eq!(h.mem.read_u8(marks.active), 0);
        assert_eq!(h.mem.read_u32(ENTRY - 8), 0x1234, "the probe leaves ecx");
        assert_eq!(globals(&h.mem), before, "0x4e0300..0x4e0340");
    }

    #[test]
    fn aim_candidates_answers_zero_for_a_closed_cone() {
        let mut h = Host { mem: Mem::new(), calls: Vec::new(), found: 0, aim: AimScript::default() };
        let params = 0x0063_0000;
        // Range floats 1, 3, 7: 0, -0, NaN.
        for (k, v) in [0x3f80_0000, 0, 0x3f80_0000, 0x8000_0000, 0, 0, 0xbf80_0000, 0x7fc0_0000].into_iter().enumerate() {
            h.mem.write_u32(params + 4 * k as u32, v);
        }
        h.mem.write_u32(ENTRY + 4, params);
        assert_eq!(block_on(aim_candidates(&mut h, &Marks::RETAIL, ENTRY, 0)), 0, "the range is not above zero");
        assert!(h.calls.is_empty());
        assert_eq!(h.mem.read_u32(ENTRY - 4), AIM_PROBE_RETURN);
    }

    #[test]
    fn past_2048_slots_players_bsp_switch_moves_through_the_relocated_array() {
        let marks = raised();
        let mut h = Host { mem: Mem::new(), calls: Vec::new(), found: 0, aim: AimScript::default() };
        let m = &mut h.mem;
        // One player counted (no placement), switch 1 pending: target
        // point 2 at (5, 6, 7), source point 0 at (1, 1, 1).
        let (pg, scenario, switches, pts) = (0x0065_0000, 0x0065_0100, 0x0065_0200, 0x0065_0400);
        m.write_u32(global::PLAYER_GLOBALS.base, pg);
        m.write_u32(pg, 1);
        m.write_u16(pg + PlayerGlobals::PENDING_SWITCH.offset, 1);
        m.write_u32(pg + PlayerGlobals::SWITCHING_PLAYER.offset, 0xec00_0000);
        m.write_u32(global::SCENARIO.base, scenario);
        m.write_u32(scenario + ScenarioSwitches::SWITCHES.offset, switches);
        m.write_u32(scenario + ScenarioSwitches::POINTS.offset, pts);
        m.write_u16(switches + 0xe + 8, 2);
        m.write_u16(switches + 0xe + 6, 0);
        for (k, (to, from)) in [(5.0f32, 1.0f32), (6.0, 1.0), (7.0, 1.0)].into_iter().enumerate() {
            m.write_u32(pts + 2 * 0x38 + 0x24 + 4 * k as u32, to.to_bits());
            m.write_u32(pts + 0x24 + 4 * k as u32, from.to_bits());
        }
        // Two players: units at slots `900` and `a00`, `a00` on a parent
        // at slot `b00`.
        let (players, rows, bits) = (0x0064_0000, 0x0064_1000, 0x0064_0200);
        m.write_u32(global::PLAYERS.base, players);
        m.write_u32(players + DatumArray::ELEMENT_SIZE.offset, Player::SIZE);
        m.write_u32(players + DatumArray::DATA.offset, rows);
        m.write_u32(players + DatumArray::HIGH_WATER.offset, 2);
        m.write_u32(players + DatumArray::BITMAP.offset, bits);
        m.write_u32(bits, 3);
        m.write_u32(rows + Player::UNIT.offset, 0xe200_0900);
        m.write_u32(rows + Player::SIZE + Player::UNIT.offset, 0xe200_0a00);
        let headers = 0x0061_0000;
        m.write_u32(points::OBJECTS.base, 0x0062_0000);
        m.write_u32(0x0062_0000 + DatumArray::DATA.offset, headers);
        for (slot, parent) in [(0x900, NONE), (0xa00, 0xe200_0b00), (0xb00, NONE)] {
            let body = 0x0100_0000 + slot * 0x100;
            m.write_u32(headers + slot * 12 + 8, body);
            m.write_u32(body + ObjectCore::PARENT.offset, parent);
        }
        let before = globals(&h.mem);
        let eax = block_on(players_bsp_switch(&mut h, &marks, ENTRY));
        assert_eq!(eax, 0x5151_0000 | (SWITCH_AFTER & 0xffff), "152340's eax");
        let moved: Vec<u32> = h.calls.iter().filter(|c| c.target == SET_POSITION).map(|c| c.args[0]).collect();
        assert_eq!(moved, [0xe200_0900, 0xe200_0b00], "each root once");
        let t = ENTRY - BSP_SWITCH_FRAME;
        let shifted: Vec<f32> = (0..3).map(|k| f32::from_bits(h.mem.read_u32(t + 0x20 + 4 * k))).collect();
        assert_eq!(shifted, [4.0, 5.0, 6.0], "the position b9dd0 left (the origin here) plus the shift");
        for slot in [0x900, 0xb00] {
            assert_eq!(h.mem.read_u32(MOVED + 4 * slot), 1, "slot {slot:#x}");
        }
        assert_eq!(h.mem.read_u32(MOVED + 4 * 0xa00), 0);
        assert!(h.calls.iter().all(|c| c.esp(ENTRY) >= ENTRY - BSP_SWITCH_FRAME - 0x10 - 4));
        assert_eq!(h.mem.read_u16(pg + PlayerGlobals::PENDING_SWITCH.offset), 0xffff);
        assert_eq!((h.mem.read_u16(rows + PlayerRow::CLEARED.offset), h.mem.read_u16(rows + Player::SIZE + PlayerRow::CLEARED.offset)), (0xffff, 0xffff));
        assert_eq!(h.mem.read_u8(marks.active), 0);
        assert_eq!(globals(&h.mem), before, "0x4e0300..0x4e0340");
    }
}
