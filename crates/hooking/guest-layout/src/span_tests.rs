//! The span methods against the field accesses they stand for
//! (docs/hooking/guest-layout/guest-layout.md, "Span accesses"): the same
//! bytes and the same fault whether the memory allows a plain span or not.

use crate::memory::GuestMemory;
use crate::testing::{FakeGuest, Logged};
use crate::{Fault, Mem, MemMut, Off, Span};

/// One mapped page, `0x1000..0x2000`, with a byte pattern; the next page
/// unmapped.
fn page() -> FakeGuest {
    let mut g = FakeGuest::new();
    let bytes: Vec<u8> = (0..0x1000u32).map(|i| (i * 7 + 3) as u8).collect();
    g.put(0x1000, &bytes);
    g
}

fn both(g: &FakeGuest) -> (Logged<FakeGuest>, Logged<FakeGuest>) {
    (Logged::new(g.clone(), true), Logged::new(g.clone(), false))
}

const FIELDS: [(u32, u32); 3] = [(0, 4), (4, 2), (0x10, 4)];

#[test]
fn a_span_read_gives_the_field_reads_bytes_in_one_access() {
    let (plain, each) = both(&page());
    let (mut a, mut b) = ([0u8; 0x14], [0u8; 0x14]);
    plain.read_fields(0x1100, &mut a, &FIELDS).unwrap();
    each.read_fields(0x1100, &mut b, &FIELDS).unwrap();
    for &(off, len) in &FIELDS {
        let r = off as usize..(off + len) as usize;
        assert_eq!(a[r.clone()], b[r]);
    }
    assert_eq!((plain.count(), each.count()), (1, 3));
}

#[test]
fn a_span_read_over_an_unmapped_page_faults_where_the_field_read_does() {
    // The third field starts past the mapped page: the plain span is
    // refused and the fields are read in turn up to it.
    let (plain, each) = both(&page());
    let (mut a, mut b) = ([0u8; 0x14], [0u8; 0x14]);
    let fa = plain.read_fields(0x1ff0, &mut a, &FIELDS).unwrap_err();
    let fb = each.read_fields(0x1ff0, &mut b, &FIELDS).unwrap_err();
    assert_eq!(fa, fb);
    assert_eq!(fa, Fault { addr: 0x2000, len: 4, write: false });
    assert_eq!(*plain.log.borrow(), *each.log.borrow());
}

#[test]
fn a_span_write_stores_only_the_fields_and_coalesces_adjacent_ones() {
    let (mut plain, mut each) = both(&page());
    let image: Vec<u8> = (0..0x14u8).map(|i| 0xa0 | i).collect();
    plain.write_fields(0x1100, &image, &FIELDS).unwrap();
    each.write_fields(0x1100, &image, &FIELDS).unwrap();
    let (a, b) = (plain.inner.bytes(0x1100, 0x20).unwrap(), each.inner.bytes(0x1100, 0x20).unwrap());
    assert_eq!(a, b);
    // The gap `6..0x10` keeps the page's bytes.
    assert_eq!(a[6..0x10], page().bytes(0x1106, 10).unwrap()[..]);
    // Two runs: `0..6` (two fields) and `0x10..0x14`.
    let runs: Vec<_> = plain.log.borrow().iter().map(|a| (a.addr, a.len)).collect();
    assert_eq!(runs, [(0x1100, 6), (0x1110, 4)]);
    assert_eq!(each.count(), 3);
}

#[test]
fn a_span_write_over_an_unmapped_page_stores_and_faults_as_the_field_writes_do() {
    let (mut plain, mut each) = both(&page());
    let image = [0x55u8; 0x14];
    // Run `0..6` sits in the page, field `0x10` starts past it.
    let fa = plain.write_fields(0x1ff0, &image, &FIELDS).unwrap_err();
    let fb = each.write_fields(0x1ff0, &image, &FIELDS).unwrap_err();
    assert_eq!(fa, fb);
    assert_eq!(fa, Fault { addr: 0x2000, len: 4, write: true });
    assert_eq!(plain.inner.bytes(0x1000, 0x1000).unwrap(), each.inner.bytes(0x1000, 0x1000).unwrap());
    // A run that crosses into the unmapped page is refused whole and
    // written a field at a time: the first field lands, the second faults.
    let (mut plain, mut each) = both(&page());
    let fields = [(0, 4), (4, 4)];
    let fa = plain.write_fields(0x1ffc, &image, &fields).unwrap_err();
    let fb = each.write_fields(0x1ffc, &image, &fields).unwrap_err();
    assert_eq!((fa, fa.addr), (fb, 0x2000));
    assert_eq!(plain.inner.u32(0x1ffc).unwrap(), 0x5555_5555);
    assert_eq!(plain.inner.bytes(0x1000, 0x1000).unwrap(), each.inner.bytes(0x1000, 0x1000).unwrap());
    assert_eq!(*plain.log.borrow(), *each.log.borrow());
}

#[test]
fn a_span_gives_each_field_or_its_fault_as_its_own_read() {
    let g = page();
    let (plain, each) = both(&g);
    let (a, b) = (Span::<_, 0x10>::read(&plain, 0x1200), Span::<_, 0x10>::read(&each, 0x1200));
    assert!(a.is_plain() && !b.is_plain());
    for off in [0u32, 2, 4, 0xc] {
        assert_eq!(a.get(Off::<u32>::new(off)), b.get(Off::<u32>::new(off)));
        assert_eq!(a.get(Off::<u32>::new(off)), Off::<u32>::new(off).read(&g, 0x1200));
    }
    assert_eq!((plain.count(), each.count()), (1, 4));
    // Across the end of the page: not plain, and the field past it faults.
    let (plain, each) = both(&g);
    let (a, b) = (Span::<_, 0x10>::read(&plain, 0x1ff8), Span::<_, 0x10>::read(&each, 0x1ff8));
    assert!(!a.is_plain());
    assert_eq!(a.get(Off::<u32>::new(4)), b.get(Off::<u32>::new(4)));
    assert_eq!(a.get(Off::<u32>::new(8)), Err(Fault { addr: 0x2000, len: 4, write: false }));
    assert_eq!(b.get(Off::<u32>::new(8)), Err(Fault { addr: 0x2000, len: 4, write: false }));
}

#[test]
fn each_slot_reads_what_the_field_reads_give() {
    // Four slots of 8 bytes at 0x1800, bitmap at 0x1100: slots 0 and 2
    // live, slot 1's bit set with a zero salt, slot 3's salt set with no
    // bit.
    let mut g = page();
    g.put_u32(0x1100, 0b0111);
    for (slot, salt) in [(0u32, 0xe001u16), (1, 0), (2, 0xe003), (3, 0xe004)] {
        g.put_u16(0x1800 + slot * 8, salt);
    }
    let run = |m: &Logged<FakeGuest>| {
        let mut out = Vec::new();
        crate::datum_array::each_slot::<_, 8>(m, 0x1800, 0x1100, 4, |slot, salt, e| out.push((slot, salt, e.copied())))
            .map(|()| out)
    };
    let (plain, each) = both(&g);
    let (a, b) = (run(&plain).unwrap(), run(&each).unwrap());
    assert_eq!(a, b);
    assert_eq!(a.iter().filter(|s| s.2.is_some()).map(|s| s.0).collect::<Vec<_>>(), [0, 2]);
    // Bitmap once and each element once; per field, the word and the salt
    // of each slot and the element again when live.
    assert_eq!((plain.count(), each.count()), (5, 10));
    // Elements past the mapped page fault at the same salt.
    let (plain, each) = both(&g);
    let fault = |m: &Logged<FakeGuest>| crate::datum_array::each_slot::<_, 8>(m, 0x1ff0, 0x1100, 4, |_, _, _| {});
    assert_eq!(fault(&plain), fault(&each));
    assert_eq!(fault(&each), Err(Fault { addr: 0x2000, len: 2, write: false }));
}
