//! The light link over a scripted guest: the calls it makes, in retail's
//! order and with retail's registers and arguments, and the element it
//! leaves (`h2 disasm 0xc2d00`).

use std::collections::HashMap;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use super::*;
use crate::damage::guest::GuestMem;

const ENTRY: u32 = 0x0200_0000;
const ARRAY: u32 = 0x0010_0000;
const DATA: u32 = 0x0011_0000;
const TAGS: u32 = 0x0012_0000;
const DEFINITION: u32 = 0x0013_0000;
const OBJECT_ARRAY: u32 = 0x0014_0000;
const OBJECT_DATA: u32 = 0x0015_0000;
const BODY: u32 = 0x0016_0000;
const LIGHT: u32 = 2;
const L: u32 = DATA + LIGHT * 0x110;
const BLOCK: u32 = ENTRY - FRAME_BYTES + 0x1c;

struct Scripted {
    bytes: HashMap<u32, u8>,
    calls: Vec<GuestCall>,
    answers: HashMap<u32, u32>,
}

impl Scripted {
    /// An active light of definition tag 7 with no owner, parent or marker.
    fn new() -> Self {
        let mut s = Scripted { bytes: HashMap::new(), calls: Vec::new(), answers: HashMap::new() };
        s.write_u32(LIGHTS, ARRAY);
        s.write_u32(ARRAY + 0x44, DATA);
        s.write_u32(0x004e_3b44, TAGS);
        s.write_u32(TAGS + 7 * 16 + 8, DEFINITION);
        s.write_u32(OBJECTS, OBJECT_ARRAY);
        s.write_u32(OBJECT_ARRAY + 0x44, OBJECT_DATA);
        s.write_u32(L + 4, 7);
        s.write_u8(L + 2, 2);
        s.write_u16(L + 0x54, 0xffff);
        s.write_u32(L + 0x4c, NONE);
        s.write_u32(L + 0x58, NONE);
        s.write_u16(L + 0x48, 0xffff);
        s.put_f32(ZERO, 0.0);
        s
    }
    fn run(&mut self) {
        let mut f = std::pin::pin!(link(self, ENTRY, LIGHT));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(f.as_mut().poll(&mut cx).is_ready(), "a scripted host answers at once");
    }
    fn targets(&self) -> Vec<u32> {
        self.calls.iter().map(|c| c.target).collect()
    }
    fn call(&self, target: u32) -> &GuestCall {
        self.calls.iter().find(|c| c.target == target).expect("the call was made")
    }
}

impl GuestMem for Scripted {
    fn read_u8(&self, at: u32) -> u8 {
        self.bytes.get(&at).copied().unwrap_or(0)
    }
    fn read_u16(&self, at: u32) -> u16 {
        u16::from_le_bytes([self.read_u8(at), self.read_u8(at + 1)])
    }
    fn read_u32(&self, at: u32) -> u32 {
        u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.bytes.insert(at, v);
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at + i as u32, b);
        }
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at + i as u32, b);
        }
    }
    fn header(&self, _: Datum) -> u32 {
        unreachable!("the link reads no object header through the guest")
    }
    fn definition(&self, tag: u32) -> u32 {
        let entries = self.read_u32(0x004e_3b44);
        self.read_u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _: Datum) -> u32 {
        unreachable!("the link reads no damage information")
    }
    fn enter(&mut self, lowest: u32) {
        assert_eq!(lowest, ENTRY - FRAME_BYTES);
    }
}

impl Callout for Scripted {
    async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
        let eax = self.answers.get(&c.target).copied().unwrap_or(0);
        self.calls.push(c);
        Regs { eax, ..Regs::default() }
    }
}

fn vector(s: &mut Scripted, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        s.put_f32(at + i as u32 * 4, x);
    }
}

fn read_vector(s: &Scripted, at: u32) -> [f32; 3] {
    [s.f32_at(at), s.f32_at(at + 4), s.f32_at(at + 8)]
}

#[test]
fn an_inactive_light_makes_no_call() {
    let mut s = Scripted::new();
    s.write_u8(L + 2, 1);
    s.run();
    assert!(s.calls.is_empty());
    assert_eq!(s.read_u8(L + 2), 1);
}

#[test]
fn a_marker_light_takes_the_marker_block_and_links_into_the_lists() {
    let mut s = Scripted::new();
    s.write_u8(L + 2, 2 | 4);
    s.write_u16(L + 0x54, 5);
    s.write_u32(L + 0x4c, 0xe100_0003);
    s.write_u32(L + 0x24, 2.0f32.to_bits());
    s.write_u32(L + 0x10, NONE);
    s.answers.insert(addr::NAME, 0x44);
    vector(&mut s, BLOCK + 0x60, [1.0, 2.0, 3.0]);
    vector(&mut s, BLOCK + 0x3c, [0.5, 0.25, 0.125]);
    vector(&mut s, BLOCK + 0x54, [7.0, 8.0, 9.0]);
    s.run();

    assert_eq!(
        s.targets(),
        [addr::C0840, addr::NAME, addr::MARKER_TRANSFORMS, addr::C28B0, addr::LOCATION, addr::OBJECT_LOCATION, addr::LIST_ADD]
    );
    let c = s.call(addr::C0840);
    assert_eq!((c.eax, c.esi, c.args.as_slice()), (Some(L + 0x90), Some(L + 0x84), [L + 0xa0, L + 0x9c].as_slice()));
    let c = s.call(addr::NAME);
    assert_eq!((c.eax, c.ecx), (Some(5), Some(0xe100_0003)));
    let c = s.call(addr::MARKER_TRANSFORMS);
    assert_eq!((c.ebx, c.ecx, c.args.as_slice()), (Some(BLOCK), Some(0), [0xe100_0003, 0x44, 1].as_slice()));
    assert_eq!(read_vector(&s, L + 0x84), [1.0, 2.0, 3.0]);
    assert_eq!(read_vector(&s, L + 0xac), [0.5, 0.25, 0.125]);
    assert_eq!(read_vector(&s, L + 0xb8), [7.0, 8.0, 9.0]);
    assert_eq!(read_vector(&s, L + 0x90), [1.5, 2.25, 3.125]);
    let c = s.call(addr::LOCATION);
    assert_eq!((c.edx, c.esi), (Some(L + 0x38), Some(L + 0x44)));
    let c = s.call(addr::OBJECT_LOCATION);
    assert_eq!((c.eax, c.ecx), (Some(L + 0x44), Some(0xe100_0003)));
    let c = s.call(addr::LIST_ADD);
    assert_eq!(c.eax, Some(0));
    assert_eq!(
        c.args,
        [LIGHT_LISTS, LIGHT, L + 0x10, L + 0x18, 2.0f32.to_bits(), L + 0x44, 0, 0, ENTRY - FRAME_BYTES + 0x13]
    );
    assert_eq!(s.read_u8(L + 2), 2 | 4 | 8);
}

#[test]
fn a_marker_frame_that_answers_yes_replaces_the_block() {
    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x20);
    s.write_u16(L + 0x54, 1);
    s.write_u32(L + 0x4c, 0xe100_0003);
    vector(&mut s, L + 0x84, [1.0, 1.0, 1.0]);
    vector(&mut s, L + 0xac, [2.0, 3.0, 4.0]);
    s.answers.insert(addr::MARKER_FRAME, 0xff01);
    s.run();
    assert_eq!(s.targets()[..2], [addr::NAME, addr::MARKER_FRAME]);
    assert!(!s.targets().contains(&addr::MARKER_TRANSFORMS));
    let c = s.call(addr::MARKER_FRAME);
    assert_eq!((c.ecx, c.args.as_slice()), (Some(0xe100_0003), [0, L + 0x84, L + 0xac, L + 0xb8].as_slice()));
    assert_eq!(read_vector(&s, L + 0x90), [3.0, 4.0, 5.0]);

    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x20);
    s.write_u16(L + 0x54, 1);
    s.write_u32(L + 0x4c, 0xe100_0003);
    s.run();
    assert!(s.targets().contains(&addr::MARKER_TRANSFORMS), "a refusal falls to the block");
}

#[test]
fn a_parent_light_turns_its_vectors_by_the_node_matrix() {
    let mut s = Scripted::new();
    let parent = 3u32;
    s.write_u32(L + 0x58, parent);
    s.write_u16(L + 0x5c, 2);
    s.write_u32(OBJECT_DATA + parent * 12 + 8, BODY);
    s.write_u16(BODY + 0x116, 0x100);
    let matrix = BODY + 0x100 + 2 * 0x34;
    s.put_f32(matrix + 0x1c, 0.5);
    s.put_f32(matrix + 0x10, 0.25);
    s.put_f32(matrix + 0x04, 2.0);
    s.put_f32(matrix + 0x08, 1.0);
    s.put_f32(matrix + 0x20, 3.0);
    s.put_f32(matrix + 0x14, 4.0);
    s.put_f32(matrix + 0x0c, 5.0);
    s.put_f32(matrix + 0x24, 6.0);
    s.put_f32(matrix + 0x18, 7.0);
    vector(&mut s, L + 0x6c, [1.0, 2.0, 3.0]);
    vector(&mut s, L + 0x78, [0.0, 1.0, 0.0]);
    vector(&mut s, L + 0x84, [10.0, 20.0, 30.0]);
    s.run();
    let c = s.call(addr::TRANSFORM_POINT);
    assert_eq!((c.eax, c.edx, c.args.as_slice()), (Some(L + 0x60), Some(L + 0x84), [matrix].as_slice()));
    // (x0, x1, x2) = (1, 2, 3): a = .5*3 + .25*2 + 2*1, b = 1*1 + 3*3 + 4*2,
    // c = 5*1 + 6*3 + 7*2.
    assert_eq!(read_vector(&s, L + 0xac), [4.0, 18.0, 37.0]);
    // (0, 1, 0): a = .25, b = 4, c = 7.
    assert_eq!(read_vector(&s, L + 0xb8), [0.25, 4.0, 7.0]);
    assert_eq!(read_vector(&s, L + 0x90), [14.0, 38.0, 67.0]);
}

#[test]
fn a_big_light_asks_the_sphere_contact_and_without_an_owner_the_centre_locates_it() {
    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x8000);
    s.write_u32(L + 0x24, 3.0f32.to_bits());
    vector(&mut s, L + 0x18, [4.0, 5.0, 6.0]);
    s.run();
    assert_eq!(
        s.targets(),
        [addr::C28B0, addr::SPHERE_CONTACT, addr::LOCATION, addr::LOCATION, addr::LIST_ADD]
    );
    let c = s.call(addr::SPHERE_CONTACT);
    assert_eq!(
        c.args,
        [0x0d80_0001, L + 0x18, 3.0f32.to_bits(), LIGHT, NONE, L + 0x18, ENTRY - FRAME_BYTES + 0x18]
    );
    assert_eq!(read_vector(&s, L + 0x38), [4.0, 5.0, 6.0]);
    let last = s.calls.iter().rev().find(|c| c.target == addr::LOCATION).unwrap();
    assert_eq!((last.edx, last.esi), (Some(L + 0x18), Some(L + 0x44)));
}

#[test]
fn a_located_or_linked_light_skips_the_contact_and_the_object_location() {
    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x8000);
    s.write_u32(L + 0x24, 3.0f32.to_bits());
    s.write_u8(L + 2, 2 | 8);
    s.run();
    assert!(!s.targets().contains(&addr::SPHERE_CONTACT), "a linked light");
    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x8000);
    s.write_u32(L + 0x24, 3.0f32.to_bits());
    s.write_u8(L + 2, 2 | 1);
    s.write_u32(L + 0x58, NONE);
    s.run();
    assert_eq!(s.targets(), [addr::C28B0, addr::SPHERE_CONTACT, addr::LOCATION, addr::LIST_ADD], "bit 0 without definition bit 3");
}

#[test]
fn a_light_that_already_has_a_location_skips_the_contact_and_the_object_location() {
    let mut s = Scripted::new();
    s.write_u32(DEFINITION, 0x8000);
    s.write_u32(L + 0x24, 3.0f32.to_bits());
    s.write_u16(L + 0x48, 4);
    s.write_u32(L + 0x4c, 0xe100_0003);
    s.run();
    assert_eq!(s.targets(), [addr::C28B0, addr::LOCATION, addr::LIST_ADD]);
}
