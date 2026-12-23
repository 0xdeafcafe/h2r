//! The follow over a scripted guest: the registers its guest calls carry
//! (`h2 disasm 0x10b8e1`).

use std::collections::HashMap;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use super::*;
use crate::damage::guest::GuestMem;

const ENTRY: u32 = 0x0200_0000;
const OBJECT_ARRAY: u32 = 0x0010_0000;
const HEADERS: u32 = 0x0011_0000;
const TAGS: u32 = 0x0012_0000;
const DEFINITION: u32 = 0x0013_0000;
const BODY: u32 = 0x0014_0000;
const TIME: u32 = 0x0015_0000;
const OBJECT: u32 = 0xe203_0003;

#[derive(Default)]
struct Scripted {
    bytes: HashMap<u32, u8>,
    calls: Vec<GuestCall>,
}

impl Scripted {
    /// An item in the world (body `+04` bit 8), not held by physics.
    fn new() -> Self {
        let mut s = Scripted::default();
        s.write_u32(OBJECTS, OBJECT_ARRAY);
        s.write_u32(OBJECT_ARRAY + 0x44, HEADERS);
        s.write_u32(HEADERS + (OBJECT & 0xffff) * 12 + 8, BODY);
        s.write_u32(TAG_ENTRIES, TAGS);
        s.write_u32(BODY, 7);
        s.write_u32(TAGS + 7 * 16 + 8, DEFINITION);
        s.write_u32(BODY + 4, 1 << 8);
        s.write_u32(GAME_TIME, TIME);
        s.put_f32(TIME + 4, 1.0 / 30.0);
        s
    }
}

impl GuestMem for Scripted {
    fn read_u8(&self, at: u32) -> u8 {
        self.bytes.get(&at).copied().unwrap_or(0)
    }
    fn read_u16(&self, at: u32) -> u16 {
        u16::from_le_bytes([self.read_u8(at), self.read_u8(at.wrapping_add(1))])
    }
    fn read_u32(&self, at: u32) -> u32 {
        u32::from(self.read_u16(at)) | u32::from(self.read_u16(at.wrapping_add(2))) << 16
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.bytes.insert(at, v);
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at.wrapping_add(i as u32), b);
        }
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at.wrapping_add(i as u32), b);
        }
    }
    fn header(&self, _: Datum) -> u32 {
        unreachable!("the follow reads the object header itself")
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(TAG_ENTRIES).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _: Datum) -> u32 {
        unreachable!("the follow reads no damage information")
    }
    fn enter(&mut self, _: u32) {}
}

impl Callout for Scripted {
    async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
        self.calls.push(c);
        Regs::default()
    }
}

impl FollowHost for Scripted {
    fn rest_write(&mut self, _: u32, _: u32) {}
}

fn run(s: &mut Scripted) {
    let mut f = std::pin::pin!(follow(s, ENTRY, OBJECT));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(f.as_mut().poll(&mut cx).is_ready(), "a scripted host answers at once");
}

/// `109a00` stores the velocity it starts from through `ebx`, which it
/// never sets: retail's follow points it at the frame's copy of the
/// velocity (`lea ebx, [esp+44h]`, `0x10b90a`). Without it the store goes
/// to address 0, an unmapped guest write at `0x109cc8` or `0x109d7b`.
#[test]
fn the_mover_call_points_ebx_at_the_frames_velocity() {
    let mut s = Scripted::new();
    run(&mut s);
    let f = ENTRY - FRAME;
    let call = s.calls.iter().find(|c| c.target == callee::MOVE).expect("109a00 is called");
    assert_eq!(call.ebx, Some(Frame::OLD_VELOCITY.at(f)));
    assert_eq!(call.esi, Some(OBJECT));
    assert_eq!(call.edi, Some(BODY + 0x88));
    assert_eq!(call.args, vec![OBJECT, Frame::PUSH.at(f), 1]);
}
