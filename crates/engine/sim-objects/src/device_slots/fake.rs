//! A host for the slot tests: sparse memory (unset bytes read 0), the
//! tables at fixed addresses, and a log of the guest calls.

use super::SlotHost;
use crate::machine_slots::{DoorTables, MachineSlotHost};
use std::collections::HashMap;

pub const OBJECT: u32 = 0xe200_0003;
pub const BODY: u32 = 0x7000_0100;
/// The device group array's header and its data.
pub const GROUP_ARRAY: u32 = 0x6000_0000;
pub const GROUP_DATA: u32 = 0x6100_0000;
pub const DEFINITION: u32 = 0x6200_0000;
pub const DEFINITION_DATUM: u32 = 0x0007_0005;
/// The guest word the overlay select hands the find.
pub const SLOT: u32 = 0x6400_0000;

#[derive(Default)]
pub struct Fake {
    pub mem: HashMap<u32, u8>,
    pub groups_in_scenario: i32,
    /// The datums `group_new` answers, in order; then -1.
    pub new_groups: Vec<u32>,
    pub freed_answer: u32,
    pub bsp: i16,
    pub path_data: u32,
    pub doors: Option<DoorTables>,
    pub components: u32,
    pub format: u8,
    pub mark_answer: u32,
    /// What `pose_block` answers: its `eax` and the block's address.
    pub pose: (u32, u32),
    /// The type each rigid body pointer answers.
    pub types: HashMap<u32, u32>,
    /// What `overlay_held` answers, what `overlay_find` writes to the
    /// slot, what `overlay_start` answers.
    pub held: u8,
    pub found: u32,
    pub started: u8,
    pub log: Vec<String>,
}

impl Fake {
    pub fn new() -> Self {
        let mut f = Fake { groups_in_scenario: 3, bsp: -1, ..Default::default() };
        f.set_u32(GROUP_ARRAY + 0x44, GROUP_DATA);
        f.set_u32(GROUP_ARRAY + 0x24, 12);
        f
    }

    /// Group record `i`: salt, flags, the value.
    pub fn group(&mut self, i: u32, salt: u16, flags: u16, value: f32) {
        let at = GROUP_DATA + i * 12;
        self.set_u16(at, salt);
        self.set_u16(at + 2, flags);
        self.set_u32(at + 4, value.to_bits());
    }

    pub fn fill(&mut self, at: u32, len: u32, byte: u8) {
        for i in 0..len {
            self.mem.insert(at + i, byte);
        }
    }
}

impl SlotHost for Fake {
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
    fn set_u16(&mut self, addr: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.mem.insert(addr + i as u32, b);
        }
    }
    fn set_u32(&mut self, addr: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.mem.insert(addr + i as u32, b);
        }
    }
    fn peek_u32(&self, addr: u32) -> u32 {
        self.u32(addr)
    }
    fn object_body(&self, _: u32) -> u32 {
        BODY
    }
    fn definition(&self, _: u32) -> u32 {
        DEFINITION
    }
    fn group_array(&self) -> u32 {
        GROUP_ARRAY
    }
    fn scenario_group_count(&self) -> i32 {
        self.groups_in_scenario
    }
    async fn group_new(&mut self) -> u32 {
        self.log.push("group_new".into());
        if self.new_groups.is_empty() { u32::MAX } else { self.new_groups.remove(0) }
    }
    async fn group_free(&mut self, datum: u32) -> u32 {
        self.log.push(format!("group_free {datum:#x}"));
        self.freed_answer
    }
    async fn overlay_a(&mut self, object: u32) {
        self.log.push(format!("overlay_a {object:#x}"));
    }
    async fn overlay_b(&mut self, object: u32) {
        self.log.push(format!("overlay_b {object:#x}"));
    }
    fn overlay_slot(&self) -> u32 {
        SLOT
    }
    async fn overlay_held(&mut self, anim: u32, name: u32, record: u32) -> u8 {
        self.log.push(format!("held {anim:#x} {name:#x} {record:#x}"));
        self.held
    }
    async fn overlay_find(&mut self, name: u32, anim: u32, args: [u32; 8]) {
        self.log.push(format!("find {name:#x} {anim:#x} {args:x?}"));
        let found = self.found;
        self.set_u32(SLOT, found);
    }
    async fn overlay_start(&mut self, record: u32, graph: u32, args: [u32; 5]) -> u8 {
        self.log.push(format!("start {record:#x} {graph:#x} {args:x?}"));
        self.started
    }
    async fn mark_chain(&mut self, object: u32) -> u32 {
        self.log.push(format!("mark_chain {object:#x}"));
        self.mark_answer
    }
}

impl MachineSlotHost for Fake {
    fn current_bsp(&self) -> i16 {
        self.bsp
    }
    fn pathfinding_data(&self) -> u32 {
        self.path_data
    }
    fn door_tables(&self) -> DoorTables {
        self.doors.expect("a door test sets the tables")
    }
    fn components(&self) -> u32 {
        self.components
    }
    fn format_code(&self, datum: u32) -> u8 {
        assert_eq!(datum, DEFINITION_DATUM);
        self.format
    }
    async fn mark(&mut self, object: u32) -> u32 {
        self.log.push(format!("mark {object:#x}"));
        self.mark_answer
    }
    async fn path_link(&mut self, object: u32, data: u32) {
        self.log.push(format!("path_link {object:#x} {data:#x}"));
    }
    async fn pose_block(&mut self, object: u32) -> (u32, u32) {
        self.log.push(format!("pose_block {object:#x}"));
        self.pose
    }
    async fn rigid_type(&mut self, rigid: u32) -> u32 {
        self.log.push(format!("rigid_type {rigid:#x}"));
        self.types.get(&rigid).copied().unwrap_or(0)
    }
    async fn sync_a(&mut self, index: u32, component: u32) {
        self.log.push(format!("sync_a {index} {component:#x}"));
    }
    async fn sync_b(&mut self, index: u32, component: u32) {
        self.log.push(format!("sync_b {index} {component:#x}"));
    }
    async fn place(&mut self, matrix: u32, index: u32, component: u32) {
        self.log.push(format!("place {matrix:#x} {index} {component:#x}"));
    }
    async fn place_one(&mut self, matrix: u32, index: u32, component: u32) {
        self.log.push(format!("place_one {matrix:#x} {index} {component:#x}"));
    }
}
