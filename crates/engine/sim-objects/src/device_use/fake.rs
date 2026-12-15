//! A host for the use tests: sparse memory (unset bytes read 0), the
//! tables at fixed addresses, a log of the guest calls and their scripted
//! answers.

use super::{Marker, UseHost};
use std::collections::HashMap;

/// The object, group and player datum arrays' headers.
pub const OBJECTS: u32 = 0x6000_0000;
pub const GROUPS: u32 = 0x6100_0000;
pub const PLAYERS: u32 = 0x6200_0000;
/// Their data, and the tag table.
pub const OBJECT_DATA: u32 = 0x6010_0000;
pub const GROUP_DATA: u32 = 0x6110_0000;
pub const GROUP_BITS: u32 = 0x6120_0000;
pub const PLAYER_DATA: u32 = 0x6210_0000;
pub const TAGS: u32 = 0x6300_0000;
/// The block `view` answers.
pub const VIEW: u32 = 0x6400_0000;
/// The group set's iterator block.
pub const ITERATOR: u32 = 0x6500_0000;

#[derive(Default)]
pub struct Fake {
    pub mem: HashMap<u32, u8>,
    pub log: Vec<String>,
    pub mark_answer: u32,
    pub set_answer: u32,
    pub trigger_answer: u32,
    pub marker: Option<Marker>,
    pub aim_answer: u32,
    pub consider_answer: u32,
    /// The bodies `object_next` answers in turn, each with the handle it
    /// writes at the iterator's `+8`; 0 after the last.
    pub next: Vec<(u32, u32)>,
}

impl Fake {
    pub fn new() -> Self {
        let mut f = Fake::default();
        f.set_u32(OBJECTS + 0x24, 12);
        f.set_u32(OBJECTS + 0x38, 0x200);
        f.set_u32(OBJECTS + 0x44, OBJECT_DATA);
        f.set_u32(GROUPS + 0x24, 12);
        f.set_u32(GROUPS + 0x38, 0);
        f.set_u32(GROUPS + 0x44, GROUP_DATA);
        f.set_u32(GROUPS + 0x48, GROUP_BITS);
        f.set_u32(PLAYERS + 0x44, PLAYER_DATA);
        f
    }

    /// Object slot `index` with `salt`, header type `kind` and body `body`,
    /// the body's type byte (`+aa`) the same. The datum.
    pub fn object(&mut self, index: u32, salt: u16, kind: u8, body: u32) -> u32 {
        let at = OBJECT_DATA + index * 12;
        self.set_u16(at, salt);
        self.set_u8(at + 3, kind);
        self.set_u32(at + 8, body);
        self.set_u8(body + 0xaa, kind);
        (u32::from(salt) << 16) | index
    }

    /// Tag datum slot `index`'s data at `data`.
    pub fn tag(&mut self, index: u32, data: u32) {
        self.set_u32(TAGS + index * 16 + 8, data);
    }

    /// Group record `i`: salt, flags, the value and the second float.
    pub fn group(&mut self, i: u32, salt: u16, flags: u16, value: f32, initial: f32) {
        let at = GROUP_DATA + i * 12;
        self.set_u16(at, salt);
        self.set_u16(at + 2, flags);
        self.set_u32(at + 4, value.to_bits());
        self.set_u32(at + 8, initial.to_bits());
    }

    pub fn set_f32(&mut self, addr: u32, v: f32) {
        self.set_u32(addr, v.to_bits());
    }

    pub fn f32(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32(addr))
    }

    pub fn set_u16(&mut self, addr: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.mem.insert(addr + i as u32, b);
        }
    }
}

impl UseHost for Fake {
    fn u8(&self, addr: u32) -> u8 {
        self.mem.get(&addr).copied().unwrap_or(0)
    }
    fn u16(&self, addr: u32) -> u16 {
        u16::from_le_bytes([self.u8(addr), self.u8(addr + 1)])
    }
    fn u32(&self, addr: u32) -> u32 {
        u32::from_le_bytes([self.u8(addr), self.u8(addr + 1), self.u8(addr + 2), self.u8(addr + 3)])
    }
    fn set_u8(&mut self, addr: u32, v: u8) {
        self.mem.insert(addr, v);
    }
    fn set_u32(&mut self, addr: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.mem.insert(addr + i as u32, b);
        }
    }
    fn peek_u32(&self, addr: u32) -> u32 {
        self.u32(addr)
    }
    fn iterator(&self) -> u32 {
        ITERATOR
    }

    fn object_array(&self) -> u32 {
        OBJECTS
    }
    fn object_body(&self, object: u32) -> u32 {
        self.u32(OBJECT_DATA + (object & 0xffff) * 12 + 8)
    }
    fn definition(&self, datum: u32) -> u32 {
        self.u32(TAGS + ((datum & 0xffff) << 4) + 8)
    }
    fn group_array(&self) -> u32 {
        GROUPS
    }
    fn player_array(&self) -> u32 {
        PLAYERS
    }

    async fn mark_chain(&mut self, object: u32) -> u32 {
        self.log.push(format!("mark {object:#x}"));
        self.mark_answer
    }
    async fn group_set(&mut self, group: u32, value: f32) -> u32 {
        self.log.push(format!("group_set {group:#x} {value:?}"));
        self.set_answer
    }
    async fn object_next(&mut self, iterator: u32) -> u32 {
        self.log.push(format!("next {iterator:#x}"));
        if self.next.is_empty() {
            return 0;
        }
        let (body, handle) = self.next.remove(0);
        self.set_u32(iterator + 8, handle);
        body
    }
    async fn attach_effect(&mut self, effect: u32, flags: u32) {
        self.log.push(format!("effect {effect:#x} {flags:#x}"));
    }
    async fn group_trigger(&mut self, object: u32, field: u32) -> u32 {
        self.log.push(format!("group trigger {object:#x} {field:#x}"));
        self.trigger_answer
    }
    async fn group_set_immediate(&mut self, group: u32, value: f32) {
        self.log.push(format!("immediate {group:#x} {value:?}"));
    }
    async fn trigger(&mut self, object: u32, field: u32) -> u32 {
        self.log.push(format!("trigger {object:#x} {field:#x}"));
        self.trigger_answer
    }
    async fn marker(&mut self, object: u32) -> Marker {
        self.log.push(format!("marker {object:#x}"));
        self.marker.expect("a test that reaches the marker sets one")
    }
    async fn view(&mut self, unit: u32) -> u32 {
        self.log.push(format!("view {unit:#x}"));
        VIEW
    }
    async fn aim(&mut self, centre: u32, origin: u32, direction: u32, radius: u32) -> u32 {
        self.log.push(format!("aim {centre:#x} {origin:#x} {direction:#x} {radius:#x}"));
        self.aim_answer
    }
    async fn consider(&mut self, best: u32, candidate: u32, player: u32) -> u32 {
        self.log.push(format!("consider {best:#x} {candidate:#x} {player:#x}"));
        self.consider_answer
    }
}
