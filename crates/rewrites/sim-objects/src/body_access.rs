//! Reads and writes of an object's body at a body offset, for the parts of
//! a type's body that have no record yet (the slices of
//! docs/rewrites/sim-world/sim-world-design.md name them as they type them). Each is a
//! named panic outside the body: a typed system that reads past a body has
//! the wrong object.

use crate::table::ObjectRecord;

impl ObjectRecord {
    fn body_at(&self, who: &str, at: usize, n: usize) -> &[u8] {
        self.body.get(at..at + n).unwrap_or_else(|| {
            panic!("ObjectRecord::{who}: body +{at:#x}..+{:#x} is outside the {:#x}-byte body (type {})", at + n, self.body.len(), self.kind)
        })
    }

    fn body_at_mut(&mut self, who: &str, at: usize, n: usize) -> &mut [u8] {
        let (len, kind) = (self.body.len(), self.kind);
        self.body.get_mut(at..at + n).unwrap_or_else(|| {
            panic!("ObjectRecord::{who}: body +{at:#x}..+{:#x} is outside the {len:#x}-byte body (type {kind})", at + n)
        })
    }

    pub fn body_u8(&self, at: usize) -> u8 {
        self.body_at("body_u8", at, 1)[0]
    }

    pub fn body_u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.body_at("body_u16", at, 2).try_into().expect("two bytes"))
    }

    pub fn body_u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.body_at("body_u32", at, 4).try_into().expect("four bytes"))
    }

    pub fn set_body_u8(&mut self, at: usize, v: u8) {
        self.body_at_mut("set_body_u8", at, 1)[0] = v;
    }

    pub fn set_body_u16(&mut self, at: usize, v: u16) {
        self.body_at_mut("set_body_u16", at, 2).copy_from_slice(&v.to_le_bytes());
    }

    pub fn set_body_u32(&mut self, at: usize, v: u32) {
        self.body_at_mut("set_body_u32", at, 4).copy_from_slice(&v.to_le_bytes());
    }

    /// A body offset the body names by a signed 16-bit distance from its
    /// start (`sx16(word) + body`): `None` when the distance is negative.
    pub fn body_offset(&self, at: usize) -> Option<usize> {
        usize::try_from(i32::from(self.body_u16(at) as i16)).ok()
    }
}
