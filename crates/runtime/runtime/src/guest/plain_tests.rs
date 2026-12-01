//! `Guest::read_plain` and `Guest::write_plain`: a span the fast page table
//! answers for in one lookup is read or stored as `read_bytes` and
//! `write_bytes` would, barrier included; any other span is refused and
//! left untouched.

use super::*;
use crate::guest::Permissions;
use crate::watch::CONTIGUOUS_BASE;

const PA: u32 = 0x0004_0000;

/// Two RW pages at 0x10000, a read-only page at 0x12000, nothing after.
fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(0x10000, 0x2000, PA, Permissions::RW).unwrap();
    g.map(0x12000, 0x1000, PA + 0x2000, Permissions::READ).unwrap();
    g.prepare_fast_pages();
    let bytes: Vec<u8> = (0..0x2000u32).map(|i| (i * 13 + 1) as u8).collect();
    g.write_bytes(0x10000, &bytes, 1).unwrap();
    g
}

/// The three pages' physical bytes.
fn region(g: &Guest) -> Vec<u8> {
    g.physical_ram()[PA as usize..(PA + 0x3000) as usize].to_vec()
}

#[test]
fn a_plain_read_is_the_read_it_stands_for_inside_one_page() {
    let g = guest();
    let (mut a, mut b) = ([0u8; 0x40], [0u8; 0x40]);
    assert!(g.read_plain(0x10f00, &mut a));
    g.read_bytes(0x10f00, &mut b, 1).unwrap();
    assert_eq!(a, b);
    assert!(g.read_plain(0x12010, &mut a), "a read-only page reads plainly");
    // Across a page boundary, into an unmapped page, or empty: refused,
    // the buffer untouched.
    let mut c = [0xeeu8; 0x40];
    assert!(!g.read_plain(0x10fe0, &mut c));
    assert!(!g.read_plain(0x12fe0, &mut c));
    assert!(!g.read_plain(0x13000, &mut c));
    assert!(!g.read_plain(0x10000, &mut []));
    assert_eq!(c, [0xee; 0x40]);
}

#[test]
fn a_plain_write_stores_and_notes_what_write_bytes_would() {
    let (mut a, mut b) = (guest(), guest());
    let ida = a.subscribe_writes("plain a");
    let idb = b.subscribe_writes("plain b");
    a.watch_writes(ida, CONTIGUOUS_BASE | PA, 0x2000).unwrap();
    b.watch_writes(idb, CONTIGUOUS_BASE | PA, 0x2000).unwrap();
    let data = [0x5au8; 0x20];
    assert!(a.write_plain(0x10100, &data));
    b.write_bytes(0x10100, &data, 1).unwrap();
    assert_eq!(region(&a), region(&b));
    assert!(a.has_dirty(ida) && b.has_dirty(idb));
    // A read-only page, a page crossing or an unmapped page: refused,
    // nothing stored.
    let before = region(&a);
    assert!(!a.write_plain(0x12000, &data));
    assert!(!a.write_plain(0x11ff0, &data));
    assert!(!a.write_plain(0x13000, &data));
    assert_eq!(region(&a), before);
}

#[test]
fn a_plain_write_in_a_trial_is_undone_with_it() {
    let mut g = guest();
    let before = g.u32(0x10200).unwrap();
    let (done, _) = g.trial(|g| g.write_plain(0x10200, &[1, 2, 3, 4]));
    assert!(done);
    assert_eq!(g.u32(0x10200).unwrap(), before);
}
