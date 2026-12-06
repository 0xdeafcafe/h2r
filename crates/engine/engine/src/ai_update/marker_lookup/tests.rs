use super::*;
use crate::function_eval::constant::ONE;
use guest_layout::memory::FlatMemory;
use guest_layout::points::{OBJECTS, TAG_ENTRIES};
use sim_objects::ObjectRecord;

const HEADER: u32 = 0x0050_0000;
const SLOTS: u32 = 0x0050_1000;
const BODY: u32 = 0x0060_0000;
const TAGS: u32 = 0x0061_0000;
const DEF: u32 = 0x0061_1000;
const MODEL: u32 = 0x0061_2000;
const RENDER: u32 = 0x0061_3000;
const FRAME: u32 = 0x007f_0000;
const OUT: u32 = 0x007e_0000;
/// The eye marker's name.
const NAME: u32 = 0x0400_0095;

/// Flat memory as the marker port reads it.
struct Flat(FlatMemory);

impl Memory for Flat {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.read(addr, dst).map_err(|f| fault(f.addr, f.len as usize, Access::Read))
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.write(addr, src).map_err(|f| fault(f.addr, f.len as usize, Access::Write))
    }
}

/// A body of an unparented object whose definition is `DEF`, holding a node matrix block at `+0x100`
/// (scale 1.0, a distinct word a cell), mirrored when `mirror`.
fn body(mirror: bool) -> Vec<u8> {
    let mut b = vec![0u8; 0x200];
    let mut word = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    word(0, 1);
    word(4, u32::from(mirror) << 10);
    word(0x14, u32::MAX);
    for i in 0..13 {
        word(0x100 + 4 * i, 0x3f80_0000 + i as u32);
    }
    b[0x116..0x118].copy_from_slice(&0x100u16.to_le_bytes());
    b
}

/// The guest's image: the tags, and the one object at slot 0 the way a scatter leaves it. `model` is the
/// render model's group count, none for a definition with no model.
fn guest(body: &[u8], model: Option<u32>) -> Flat {
    let mut g = Flat(FlatMemory::new(0, 0x0080_0000));
    let word = |g: &mut Flat, a: u32, v: u32| g.set_u32(a, v).unwrap();
    word(&mut g, ONE, 0x3f80_0000);
    word(&mut g, OBJECTS.base, HEADER);
    word(&mut g, HEADER + 0x44, SLOTS);
    word(&mut g, SLOTS + 8, BODY);
    g.write_bytes(BODY, body, 1).unwrap();
    word(&mut g, TAG_ENTRIES.base, TAGS);
    word(&mut g, TAGS + 16 + 8, DEF);
    word(&mut g, DEF + 0x38, model.map_or(u32::MAX, |_| 2));
    if let Some(groups) = model {
        word(&mut g, TAGS + 2 * 16 + 8, MODEL);
        word(&mut g, MODEL + 4, 3);
        word(&mut g, TAGS + 3 * 16 + 8, RENDER);
        word(&mut g, RENDER + 0x58, groups);
    }
    g
}

fn table(body: &[u8]) -> (ObjectTable, u32) {
    let mut table = ObjectTable::default();
    let record = ObjectRecord { flags: 0, kind: 0, cluster: 0, body_size: 0x200, body_addr: BODY, body: body.to_vec() };
    let h = table.alloc(record).expect("room");
    assert_eq!(h.index(), 0);
    (table, h.raw())
}

/// What the guest call answers: `eax` and the 0x70 bytes at `OUT`.
fn guest_call(g: &mut Flat, object: u32, name: u32, capacity: u32) -> (u32, [u8; 0x70]) {
    let eax = marker::lookup(g, MXCSR, FRAME, object, name, capacity, OUT).unwrap();
    let mut out = [0u8; 0x70];
    g.read_bytes(OUT, &mut out, 1).unwrap();
    (eax, out)
}

fn direct(g: &Flat, table: &ObjectTable, object: u32, name: u32, capacity: u32, held: [u8; 0x70]) -> Option<(u32, [u8; 0x70])> {
    let mut out = held;
    let eax = lookup(&g.0, table, object, name, capacity, FRAME, OUT, &mut out)?;
    Some((eax, out))
}

/// An object with no model answers its root frame: the same `eax` and bytes (the identity block, the node
/// matrix, negated on the left column when mirrored) as the guest call over the guest's own objects.
#[test]
fn a_root_frame_is_what_the_guest_call_writes() {
    for mirror in [false, true] {
        let body = body(mirror);
        let (table, object) = table(&body);
        let mut g = guest(&body, None);
        let held = [0xa5u8; 0x70];
        g.write_bytes(OUT, &held, 1).unwrap();
        let want = guest_call(&mut g, object, NAME, 1);
        assert_eq!(direct(&g, &table, object, NAME, 1, held), Some(want), "mirror {mirror}");
        assert_ne!(want.1, held, "the frame was written");
    }
}

/// A model with no marker groups finds none and answers the root frame too (`b8ded`'s zero count).
#[test]
fn a_model_without_groups_answers_the_root_frame() {
    let body = body(false);
    let (table, object) = table(&body);
    let mut g = guest(&body, Some(0));
    g.write_bytes(OUT, &[7u8; 0x70], 1).unwrap();
    let want = guest_call(&mut g, object, NAME, 1);
    assert_eq!(direct(&g, &table, object, NAME, 1, [7u8; 0x70]), Some(want));
}

/// The lookup reads the object as the table holds it now, not the guest's older copy of it.
#[test]
fn the_table_not_the_guest_is_read() {
    let fresh = body(true);
    let (table, object) = table(&fresh);
    let mut stale = body(false);
    stale[0x100..0x104].copy_from_slice(&0x4000_0000u32.to_le_bytes());
    let g = guest(&stale, None);
    let mut agreeing = guest(&fresh, None);
    let want = guest_call(&mut agreeing, object, NAME, 1);
    assert_eq!(direct(&g, &table, object, NAME, 1, [0; 0x70]), Some(want));
}

/// A buffer too small for the root frame is not answered, and is left as it was: the caller makes the guest call.
#[test]
fn a_short_buffer_is_left_to_the_guest_call() {
    let body = body(false);
    let (table, object) = table(&body);
    let g = guest(&body, None);
    let mut out = [9u8; 0x20];
    assert_eq!(lookup(&g.0, &table, object, NAME, 1, FRAME, OUT, &mut out), None);
    assert_eq!(out, [9u8; 0x20]);
}

/// An object the table does not hold is not answered from the guest's copy of its slot.
#[test]
fn a_free_slot_is_left_to_the_guest_call() {
    let body = body(false);
    let (table, _) = table(&body);
    let g = guest(&body, None);
    let mut out = [0u8; 0x70];
    assert_eq!(lookup(&g.0, &table, 0x8001_0005, NAME, 1, FRAME, OUT, &mut out), None);
}
