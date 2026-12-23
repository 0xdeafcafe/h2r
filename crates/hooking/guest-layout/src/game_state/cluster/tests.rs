use super::*;
use crate::datum::layout;
use crate::global;
use crate::game_state::{ALLOCATE_ENTRY, CRC_TABLE_READY};
use crate::testing::FakeGuest;
use std::task::{Context, Poll, Waker};

const BLOCK: u32 = 0x0100_0000;
const ALLOCATOR: u32 = 0x0051_0000;
const VTABLE: u32 = 0x0045_3498;
const OTHER_ALLOCATE: u32 = 0x0012_4750;
/// `1cabc0`'s entry `ESP`, with the stack mapped far below it.
const ENTRY: u32 = 0x0070_0800;
const OUT: u32 = 0x004e_0310;
const NAME: u32 = 0x0045_3234;

const TABLE: Table = Table { out: OUT, name: NAME, element: 0, count: LIST_COUNT };

fn guest(allocate: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    for (at, len) in [
        (BLOCK, 0x10_0000),
        (0x004e_0000, 0x7000),
        (0x0055_e000, 0x1000),
        (ALLOCATOR, 0x1000),
        (VTABLE & !0xfff, 0x1000),
        (0x0045_3000, 0x3000),
        (ENTRY - 0x1000, 0x1100),
    ] {
        g.map(at, len);
    }
    g.put_u32(global::GAME_STATE_BASE.base, BLOCK).put_u32(global::GAME_STATE_USED.base, 0x40).put_u32(global::GAME_STATE_CRC.base, 0x1234_5678);
    g.put_u32(global::GAME_STATE_ALLOCATOR.base, ALLOCATOR).put_u32(ALLOCATOR, VTABLE).put_u32(VTABLE, allocate);
    g.put(NAME, b"light\0").put(CLUSTER_FORMAT, b"cluster %s\0").put(REFERENCE_FORMAT, b"%s cluster\0");
    g.put(super::super::REFERENCE_FORMAT, b"%s reference\0");
    g
}

/// The calls the host was asked for, and what it answers.
struct Host {
    mem: FakeGuest,
    calls: Vec<(GuestCall, u32)>,
}

impl ClusterHost for Host {
    type Error = MemFault;

    fn mem<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> Result<T, MemFault> {
        f(&mut self.mem)
    }

    async fn call(&mut self, _: &'static str, call: GuestCall, esp: u32) -> Result<u32, MemFault> {
        let eax = match call.target {
            STRING_FORMAT => call.esi.unwrap(),
            _ => 0x5151_0000 | self.calls.len() as u32,
        };
        self.calls.push((call, esp));
        Ok(eax)
    }
}

/// Runs `f` to completion; the host's calls answer at once.
fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the host's calls never wait"),
    }
}

fn run(mem: FakeGuest, table: Table) -> (Host, Result<u32, MemFault>) {
    let mut h = Host { mem, calls: Vec::new() };
    let r = block_on(partition_new(&mut h, Frame::at(ENTRY), table));
    (h, r)
}

fn name(g: &FakeGuest, at: u32) -> String {
    let mut text = Vec::new();
    for k in 0.. {
        match g.u8(at + k).unwrap() {
            0 => break,
            b => text.push(b),
        }
    }
    String::from_utf8(text).unwrap()
}

#[test]
fn the_frame_keeps_retails_offsets_below_the_entry() {
    let f = Frame::at(ENTRY);
    assert_eq!(
        (f.heads_size(), f.name_buffer(), f.calls(), f.named_scratch()),
        (ENTRY - 0x104, ENTRY - 0x100, ENTRY - 0x114, ENTRY - 0x21c)
    );
    // The objects' `b67c0` enters `1cabc0` at `E - 0x1c`; its scratch is `E - 0x238`.
    assert_eq!(Frame::at(0x0070_0000 - 0x1c).named_scratch(), 0x0070_0000 - 0x238);
}

#[test]
fn the_heads_and_both_lists_are_made_in_rust_in_retails_order() {
    let (h, eax) = run(guest(ALLOCATE_ENTRY), TABLE);
    let g = &h.mem;
    let eax = eax.unwrap();
    assert!(h.calls.is_empty());

    let heads = BLOCK + 0x40;
    assert_eq!(g.u32(OUT).unwrap(), heads);
    assert_eq!(g.u32(ENTRY - 0x104).unwrap(), HEADS_BYTES, "the size word left in the frame");
    assert_eq!(g.u8(CRC_TABLE_READY).unwrap(), 1, "the heads' size fed the checksum");

    let (first, second) = (g.u32(OUT + 4).unwrap(), g.u32(OUT + 8).unwrap());
    assert_eq!(first, heads + HEADS_BYTES);
    assert_eq!(eax, second, "eax is the last array");
    assert!(second > first);
    // 0xc-byte elements, as the lights', then the same again.
    for array in [first, second] {
        assert_eq!(g.u32(array + layout::MAXIMUM_COUNT).unwrap(), LIST_COUNT);
        assert_eq!(g.u32(array + layout::ELEMENT_SIZE).unwrap(), 0xc);
    }
    assert_eq!(name(g, first), "cluster light reference");
    assert_eq!(name(g, second), "light cluster reference");
    assert_eq!(name(g, ENTRY - 0x100), "light cluster", "the buffer 11c9c0 left");
}

#[test]
fn the_objects_element_gives_the_first_list_its_size_and_the_second_none() {
    let table = Table { element: CLUSTER_ELEMENT, ..TABLE };
    let (h, eax) = run(guest(ALLOCATE_ENTRY), table);
    let g = &h.mem;
    eax.unwrap();
    assert_eq!(g.u32(g.u32(OUT + 4).unwrap() + layout::ELEMENT_SIZE).unwrap(), CLUSTER_ELEMENT + 0xc);
    assert_eq!(g.u32(g.u32(OUT + 8).unwrap() + layout::ELEMENT_SIZE).unwrap(), 0xc);
}

#[test]
fn another_allocator_makes_the_arrays_in_the_guest_and_the_heads_in_rust() {
    let (h, eax) = run(guest(OTHER_ALLOCATE), TABLE);
    let g = &h.mem;
    assert_eq!(g.u32(OUT).unwrap(), BLOCK + 0x40, "the heads and the formats are still Rust's");
    assert_eq!(h.calls.len(), 2);
    for (k, (c, esp)) in h.calls.iter().enumerate() {
        assert_eq!((c.target, c.eax, c.ebx, &c.args[..]), (DATA_NEW_NAMED, Some(ENTRY - 0x100), Some(LIST_COUNT), &[0u32][..]));
        assert_eq!(*esp, ENTRY - 0x114, "the call is made on the frame's own stack");
        assert_eq!(g.u32(OUT + 4 + 4 * k as u32).unwrap(), 0x5151_0000 | k as u32, "the guest's array is stored");
    }
    assert_eq!(eax.unwrap(), 0x5151_0001);
}

#[test]
fn a_format_the_rust_does_not_model_is_the_guests_to_format() {
    let mut g = guest(ALLOCATE_ENTRY);
    g.put(CLUSTER_FORMAT, b"cluster %d\0");
    let (h, eax) = run(g, Table { element: CLUSTER_ELEMENT, ..TABLE });
    eax.unwrap();
    let (c, esp) = &h.calls[0];
    assert_eq!((c.target, c.esi, c.edi, &c.args[..]), (STRING_FORMAT, Some(ENTRY - 0x100), Some(NAME_CAPACITY), &[CLUSTER_FORMAT, NAME, CLUSTER_ELEMENT][..]));
    assert_eq!(*esp, ENTRY - 0x114);
    // Its buffer is the guest's answer, so the list's own array is made in Rust from it.
    assert_eq!(h.calls.len(), 1, "the second list is all Rust");
}

/// The cursor moves before the size slot is stored: a frame that faults leaves the cursor moved,
/// the record untouched.
#[test]
fn a_frame_that_faults_leaves_the_cursor_moved_and_the_record_alone() {
    let mut h = Host { mem: guest(ALLOCATE_ENTRY), calls: Vec::new() };
    let r = block_on(partition_new(&mut h, Frame::at(0x0900_0000), TABLE));
    assert!(r.is_err());
    assert_eq!(h.mem.u32(global::GAME_STATE_USED.base).unwrap(), 0x40 + HEADS_BYTES);
    assert_eq!(h.mem.u32(OUT).unwrap(), 0);
    assert_eq!(h.mem.u32(global::GAME_STATE_CRC.base).unwrap(), 0x1234_5678);
}

#[test]
fn entering_leaves_the_return_and_the_arguments_above_the_entry() {
    let mut g = guest(ALLOCATE_ENTRY);
    Frame::at(ENTRY).enter(&mut g, 0x000c_0030, &Table { element: 0x14, ..TABLE }).unwrap();
    assert_eq!([0u32, 4, 8, 12].map(|k| g.u32(ENTRY + k).unwrap()), [0x000c_0030, OUT, NAME, 0x14]);
}
