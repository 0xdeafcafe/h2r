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
//!
//! A slot past the marks is a gap (logged once per walk) and counts as
//! marked: the object is skipped and nothing is written past the array.
//! Retail does no bound check, and within the pool the address is
//! retail's `base + 4 * slot`.

use guest_layout::entry::GuestCall;
use guest_layout::points;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::marks::{self, Marks};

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
pub const GUEST_CALLS: [u32; 3] = [MARKER_TRANSFORMS, DETACH, ATTACH];

/// The objects array's data pointer.
const DATA: u32 = 0x44;
/// A reference array's element size and data pointer.
const ELEMENT_SIZE: u32 = 0x24;
const ELEMENTS: u32 = 0x44;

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
    let arg = move |k: u32| entry.wrapping_add(4 + 4 * k);
    let first = h.read_u32(arg(0));
    let mut lists = first;
    if lists == 0 {
        lists = NONE;
        h.write_u32(arg(0), NONE);
    }
    let generation = h.read_u32(marks.generation).wrapping_add(1);
    h.write_u32(marks.generation, generation);
    h.write_u8(marks.active, 1);
    h.write_u32(s.wrapping_add(0x10), 0);
    let mut eax = first;
    let mut found: u32 = 0;
    if i16_of(u32::from(h.read_u16(arg(1)))) > 0 {
        eax = h.read_u32(LIST_COLLIDEABLE);
        h.write_u32(s.wrapping_add(0x14), lists & 1);
        let mut index: u32 = 0;
        loop {
            let clusters = h.read_u32(arg(2));
            let cluster = sx16(u32::from(h.read_u16(clusters.wrapping_add(sx16(index).wrapping_mul(2)))));
            h.write_u32(s.wrapping_add(0x18), cluster);
            let mut walk = Walk { marks, entry, found: &mut found, eax: &mut eax };
            if lists & 1 != 0 && walk.list(h, HEADS_COLLIDEABLE, None, cluster) {
                break;
            }
            if lists & 2 != 0 && walk.list(h, HEADS_OTHER, Some(LIST_OTHER), cluster) {
                break;
            }
            index = index.wrapping_add(1);
            h.write_u32(s.wrapping_add(0x10), index);
            if i16_of(index) >= i16_of(u32::from(h.read_u16(arg(1)))) {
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
                let capacity = h.read_u16(self.entry.wrapping_add(16));
                h.write_u32(mark, generation);
                if i16_of(*self.found) >= capacity as i16 {
                    return true;
                }
                let out = h.read_u32(self.entry.wrapping_add(20));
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
        let size = h.read_u32(array.wrapping_add(ELEMENT_SIZE));
        let data = h.read_u32(array.wrapping_add(ELEMENTS));
        let record = (datum & 0xffff).wrapping_mul(size).wrapping_add(data);
        (h.read_u32(record.wrapping_add(8)), h.read_u32(record.wrapping_add(4)))
    }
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
    let b = h.read_u32(entry.wrapping_add(8));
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
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let mut child = h.read_u32(body.wrapping_add(0x10));
    let mut generation = h.read_u32(marks.generation).wrapping_add(1);
    h.write_u32(marks.generation, generation);
    h.write_u8(marks.active, 1);
    let mut eax = data;
    while child != NONE {
        let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        let slot = child & 0xffff;
        eax = slot;
        let mark = marks::at_or_gap(marks, child, "marker children 13c5a0");
        let child_body = h.read_u32(data.wrapping_add(slot.wrapping_mul(12)).wrapping_add(8));
        let next = h.read_u32(child_body.wrapping_add(0xc));
        if let Some(mark) = mark
            && h.read_u32(mark) != generation
        {
            h.write_u32(mark, generation);
            let node = h.read_u8(child_body.wrapping_add(0x18)) as i8 as i16 as u16;
            if node == h.read_u16(record) {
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
                let a = h.read_u32(entry.wrapping_add(4));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;
    use crate::lights::block_on;
    use crate::limits::ObjectLimits;
    use guest_layout::entry::Regs;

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
        m.write_u32(array + ELEMENT_SIZE, RECORD);
        m.write_u32(array + ELEMENTS, data);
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
        let eax = cluster_objects(&mut m, &marks, ENTRY);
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
        assert_eq!(mark_object(&mut m, &Marks::RETAIL, 0xe200_0abc), 0x0a00, "past retail's marks: not marked");
        assert_eq!(globals(&m), before, "0x4e0300..0x4e0340");
    }

    struct Host {
        mem: Mem,
        calls: Vec<GuestCall>,
        found: u32,
    }

    crate::damage::guest::fake::delegate_guest_mem!(Host, mem);

    impl Callout for Host {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            let eax = if c.target == MARKER_TRANSFORMS { self.found } else { 0x5151_0000 | (c.target & 0xffff) };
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
        m.write_u32(0x0062_0000 + DATA, headers);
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
        Host { mem: m, calls: Vec::new(), found: 1 }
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
}
