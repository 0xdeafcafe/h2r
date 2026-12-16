//! The dispatchers reach the unit kernels as Rust: a biped under a
//! descriptor laid out as retail's runs `112070` and `112dc0` (the unit
//! level's pose and after-root) and `dd990` (the biped level's post update)
//! in Rust, in the order retail's object update calls them (the node
//! matrices' pose and after-root, then the type post update), and never
//! calls their retail addresses. A vehicle runs the unit's two, then its
//! own pose `f0f50`, all as Rust.

use std::collections::HashMap;

use super::*;
use crate::lights::block_on;
use crate::poses_crate::{CHANNEL_EVALUATE, LOOKUP, VEHICLE_FRAME, VEHICLE_POSE_CHANNELS};

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const DESC: u32 = 0x0060_6000;
const LEVELS: u32 = 0x0060_7000;
const MATRIX: u32 = 0x0060_e000;
const ESP: u32 = 0x0070_0800;
const OBJECT: u32 = 0xe200_0001;

#[derive(Debug, PartialEq, Eq)]
enum Event {
    /// A guest call: its target and the `ESP` it was made below.
    Call(u32, u32),
    /// `dd990` run as Rust, entered at this `ESP` for this object.
    BipedPost(u32, u32),
    Compose,
}

/// Guest memory (unwritten bytes read 0) and a log of what the
/// dispatchers did; every guest call answers 0.
#[derive(Default)]
struct Fake {
    mem: HashMap<u32, u8>,
    log: Vec<Event>,
}

impl Fake {
    fn put(&mut self, at: u32, v: u32) {
        self.write_u32(at, v);
    }
}

impl UpdateHost for Fake {
    fn read_u8(&self, at: u32) -> u8 {
        self.mem.get(&at).copied().unwrap_or(0)
    }
    fn read_u16(&self, at: u32) -> u16 {
        u16::from_le_bytes([self.read_u8(at), self.read_u8(at.wrapping_add(1))])
    }
    fn read_u32(&self, at: u32) -> u32 {
        u32::from_le_bytes(std::array::from_fn(|i| self.read_u8(at.wrapping_add(i as u32))))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.mem.insert(at, v);
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.mem.insert(at.wrapping_add(i as u32), b);
        }
    }
    async fn call(&mut self, _: &'static str, low: u32, c: GuestCall) -> Regs {
        self.log.push(Event::Call(c.target, low));
        Regs::default()
    }
    fn compose(&mut self, _: u32, _: u32) {
        self.log.push(Event::Compose);
    }
    async fn creature_post_update(&mut self, entry: u32, object: u32) {
        panic!("a unit reached the creature's post update ({entry:#x}, {object:#x})");
    }
    async fn biped_post_update(&mut self, entry: u32, object: u32) {
        self.log.push(Event::BipedPost(entry, object));
    }
}

/// Slot 1 a biped (type 0) whose descriptor's levels (object, unit, biped)
/// hold retail's functions: the unit's pose and after-root, the biped's
/// post update. See [`unit_world`].
fn biped() -> Fake {
    let mut f = unit_world(Kind::Biped);
    f.put(LEVELS + 0x200 + POST_SLOT, points::BIPED_POST_UPDATE.base);
    f
}

/// Slot 1 a vehicle (type 1): the unit's pose and after-root, then the
/// vehicle's own pose `f0f50` at level 2.
fn vehicle() -> Fake {
    let mut f = unit_world(Kind::Vehicle);
    f.put(LEVELS + 0x200 + POSE_SLOT, points::VEHICLE_POSE.base);
    f
}

/// Slot 1 of the unit kind `k` under a descriptor of three levels at
/// [`LEVELS`], `0x100` apart, the unit level holding retail's pose and
/// after-root; the pose's three arguments above [`ESP`]. The rest of
/// memory reads 0, so `112070` evaluates its base channel first (`U+9c`
/// not none) and `112dc0` looks its parent up first (`U+28` not none).
fn unit_world(k: Kind) -> Fake {
    let mut f = Fake::default();
    f.put(points::OBJECTS.base, ARRAY);
    f.put(ARRAY + DATA, DATA_AT);
    f.put(DATA_AT + HEADER_BYTES + HEADER_BODY, BODY);
    f.write_u8(BODY + BODY_KIND, k.type_byte());
    f.put(DESCRIPTORS + 4 * u32::from(k.type_byte()), DESC);
    for n in 0..3 {
        f.put(DESC + ANCESTRY + 4 * n, LEVELS + 0x100 * n);
    }
    let unit = LEVELS + 0x100;
    f.put(unit + POSE_SLOT, points::SIM_UNIT_POSE.base);
    f.put(unit + AFTER_ROOT_SLOT, points::UNIT_AFTER_ROOT.base);
    f.put(ESP + 4, 1);
    f.put(ESP + 8, 2);
    f.put(ESP + 0xc, 3);
    f
}

#[test]
fn a_biped_reaches_the_three_unit_kernels_in_retail_order() {
    let mut f = biped();
    block_on(type_pose(&mut f, ESP, OBJECT));
    let pose = f.log.len();
    f.put(ESP + 4, MATRIX);
    block_on(type_after_root(&mut f, ESP, OBJECT));
    let after_root = f.log.len();
    block_on(type_post_update(&mut f, ESP, 0, OBJECT));

    let retail = [points::SIM_UNIT_POSE.base, points::UNIT_AFTER_ROOT.base, points::BIPED_POST_UPDATE.base];
    assert!(
        !f.log.iter().any(|e| matches!(e, Event::Call(t, _) if retail.contains(t))),
        "no slot reached as a guest call: {:x?}",
        f.log
    );
    // `112070`, entered below the dispatcher's frame, its four arguments
    // and the return address: its base channel's `1c6f60` below its frame.
    let pose_entry = ESP - DISPATCH_FRAME - 4 * 5;
    assert_eq!(f.log[0], Event::Call(CHANNEL_EVALUATE, pose_entry - UNIT_POSE_FRAME), "112070 first: {:x?}", f.log);
    assert!(f.log[..pose].iter().all(|e| matches!(e, Event::Call(..))), "112070's calls: {:x?}", f.log);
    // `112dc0`: its parent's lookup, which finds nothing.
    let after_entry = ESP - DISPATCH_FRAME - 4 * 3;
    assert_eq!(f.log[pose..after_root], [Event::Call(LOOKUP, after_entry - UNIT_AFTER_ROOT_FRAME)], "112dc0 next");
    // `dd990` last, entered below the type post update's frame.
    let post_entry = ESP - TYPE_POST_FRAME - 4 * 2;
    assert_eq!(f.log[after_root..], [Event::BipedPost(post_entry, OBJECT)], "dd990 last");
    assert_eq!(f.read_u32(post_entry + 4), OBJECT, "dd990's argument where retail pushed it");
}

/// A mod's function in a unit slot stays a guest call.
#[test]
fn a_mods_unit_slot_stays_a_guest_call() {
    let mut f = biped();
    let modded = 0x0010_0010;
    f.put(LEVELS + 0x100 + POSE_SLOT, modded);
    block_on(type_pose(&mut f, ESP, OBJECT));
    assert_eq!(f.log, [Event::Call(modded, ESP - DISPATCH_FRAME)]);
}

/// A vehicle reaches the unit's pose and after-root as Rust, then its own
/// pose `f0f50` as Rust (its `f0760` the pose's last call), and has no
/// post update slot.
#[test]
fn a_vehicle_reaches_the_unit_kernels_then_its_own_pose() {
    let mut f = vehicle();
    block_on(type_pose(&mut f, ESP, OBJECT));
    let pose = f.log.len();
    f.put(ESP + 4, MATRIX);
    block_on(type_after_root(&mut f, ESP, OBJECT));
    let after_root = f.log.len();
    block_on(type_post_update(&mut f, ESP, 0, OBJECT));

    let retail = [points::SIM_UNIT_POSE.base, points::UNIT_AFTER_ROOT.base, points::VEHICLE_POSE.base];
    assert!(
        !f.log.iter().any(|e| matches!(e, Event::Call(t, _) if retail.contains(t))),
        "no slot reached as a guest call: {:x?}",
        f.log
    );
    // Both poses enter at the same `ESP`: the dispatcher's frame, four
    // arguments and the return address below `ESP`.
    let pose_entry = ESP - DISPATCH_FRAME - 4 * 5;
    assert_eq!(f.log[0], Event::Call(CHANNEL_EVALUATE, pose_entry - UNIT_POSE_FRAME), "112070 first: {:x?}", f.log);
    assert_eq!(f.log[pose - 1], Event::Call(VEHICLE_POSE_CHANNELS, pose_entry - VEHICLE_FRAME), "f0f50 last: {:x?}", f.log);
    assert_eq!(
        f.log[..pose - 1].iter().filter(|e| matches!(e, Event::Call(VEHICLE_POSE_CHANNELS, _))).count(),
        0,
        "f0f50 runs after 112070"
    );
    let after_entry = ESP - DISPATCH_FRAME - 4 * 3;
    assert_eq!(f.log[pose..after_root], [Event::Call(LOOKUP, after_entry - UNIT_AFTER_ROOT_FRAME)], "112dc0 next");
    assert_eq!(f.log.len(), after_root, "a vehicle has no post update slot: {:x?}", f.log);
}
