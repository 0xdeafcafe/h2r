//! The unit animation state over a synthetic table and a recording host.
//! Every value is invented for the test; the image's string ids are the
//! host's, answered as `IMAGE + address` unless a test sets one.

use std::collections::HashMap;

use guest_layout::Datum;

use super::tests::{Host, block_on};
use super::*;
use crate::anim_channels::{Channel, Channels, LIMITS_CHANNELS, NONE, block};
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

const IMAGE: u32 = 0xa000_0000;
/// The animation block, the channels block, and the request record.
const AB: usize = 0x350;
const LIM: usize = 0x3e0;
const REQUEST: u32 = 0x7000;

#[derive(Default)]
pub(super) struct AnimState {
    mem: HashMap<u32, u32>,
    gate: bool,
    state_yes: bool,
    names: (u32, u32),
    counter: u32,
    mount_yes: bool,
    flag_yes: bool,
}

impl AnimHost for Host {
    fn read32(&self, addr: u32) -> u32 {
        self.anim.mem.get(&addr).copied().unwrap_or(IMAGE.wrapping_add(addr))
    }
    fn read16(&self, addr: u32) -> u16 {
        self.read32(addr) as u16
    }
    fn read8(&self, addr: u32) -> u8 {
        self.read32(addr) as u8
    }
    fn tag_view<V: guest_layout::View>(&self, def: Datum) -> V {
        V::at(0x9000 + (def.raw() & 0xffff) * 0x100)
    }
    fn tick_counter(&mut self) -> u32 {
        self.anim.counter = self.anim.counter.wrapping_add(1);
        self.anim.counter
    }
    fn zero_vector(&self) -> [u32; 3] {
        [0; 3]
    }
    async fn unit_animation_update_interpolators(&mut self, _: Datum) -> bool {
        self.log.push("113910".into());
        self.anim.gate
    }
    async fn unit_animation_get_desired_seat(&mut self, _: Datum, byte: u8) -> u32 {
        self.log.push(format!("10eef0({byte:x})"));
        0x77
    }
    async fn animation_manager_update_state_animation(&mut self, block: u32, args: [u32; 5]) {
        self.log.push(format!("1cb710({block:x},{args:x?})"));
    }
    async fn unit_action_animation_event(&mut self, _: Datum, subject: u32, count: u32, argument: u32) {
        self.log.push(format!("e6a20({subject:x},{count},{argument})"));
    }
    async fn c_1c6440(&mut self, block: u32) -> u32 {
        self.log.push(format!("1c6440({block:x})"));
        0x8000
    }
    async fn unit_action_animation_finished(&mut self, _: Datum, key: u32, default: Option<u32>) -> (u32, u32) {
        self.log.push(format!("e6b00({key:x},{default:x?})"));
        self.anim.names
    }
    async fn object_prevent_animation_cache_access(&mut self, _: Datum) -> bool {
        self.log.push("bfc90".into());
        self.anim.mount_yes
    }
    async fn seat_frame(&mut self, _: Datum, _: u32, seat: i32) -> Option<SeatFrame> {
        self.log.push(format!("seat_frame({seat})"));
        Some(SeatFrame {
            position: [3.0f32.to_bits(), 2.0f32.to_bits(), 1.0f32.to_bits()],
            local: [1.0f32.to_bits(), 1.0f32.to_bits(), 1.0f32.to_bits()],
        })
    }
    async fn biped_sentinel_physics_translate_origin(&mut self, _: Datum, vector: [u32; 3], restart: bool) {
        self.log.push(format!("e5840({:?},{restart})", vector.map(f32::from_bits)));
    }
    async fn biped_stop_landing(&mut self, _: Datum) {
        self.log.push("e4300".into());
    }
    async fn unit_stop_custom_animation(&mut self, _: Datum, name: u32, _: u32) {
        self.log.push(format!("11b710({name:x})"));
    }
    async fn unit_animation_get_state(&mut self, _: Datum) -> u32 {
        self.log.push("10f5f0".into());
        0
    }
    async fn simulation_query_object_is_predicted(&mut self, _: Datum) -> bool {
        self.log.push("a7670".into());
        false
    }
    async fn object_destroy(&mut self, _: Datum) {
        self.log.push("d6bc0".into());
    }
    async fn unit_animation_state_loops(&mut self, _: Datum) -> u32 {
        self.log.push("111010".into());
        0xaaff_0000 | u32::from(!self.anim.state_yes)
    }
    async fn unit_is_in_entering_state(&mut self, _: Datum, eax: u32) -> bool {
        assert_eq!(eax, 0xaaff_0000 | u32::from(!self.anim.state_yes));
        self.log.push("c7070".into());
        false
    }
    async fn unit_animation_state_interruptable(&mut self, _: Datum, b: u32, byte: u8) -> bool {
        self.log.push(format!("1103a0({b:x},{byte})"));
        self.anim.flag_yes
    }
    async fn unit_animation_set_seat_weapons_and_state(&mut self, _: Datum, flags: u32, a: u32, b: u32, ks: [u32; 2]) -> bool {
        self.log.push(format!("10f430({flags:x},{a:x},{b:x},{ks:x?})"));
        false
    }
    async fn animation_manager_reset_state_channels(&mut self, block: u32) {
        self.log.push(format!("1ccba0({block:x})"));
    }
    async fn state_channel_paused(&mut self, block: u32) -> bool {
        self.log.push(format!("10ee20({block:x})"));
        true
    }
    async fn weapon_precache_animations(&mut self, _: Datum, weapon: Datum) {
        self.log.push(format!("1060a0({:x})", weapon.raw()));
    }
    async fn animation_manager_precache_goal(&mut self, block: u32, words: [u32; 3]) {
        self.log.push(format!("1ce180({block:x},{words:x?})"));
    }
    async fn animation_channel_update(&mut self, _: Datum, channel: u32, block: u32, k: u32) {
        self.log.push(format!("1c68c0({channel:x},{block:x},{k:x})"));
    }
    async fn animation_channel_reset(&mut self, channel: u32) {
        self.log.push(format!("1c63f0({channel:x})"));
    }
    async fn unit_animation_locate_constant_overlay(&mut self, _: Datum) {
        self.log.push("114330".into());
    }
    async fn unit_animation_action_loops(&mut self, _: Datum) -> bool {
        self.log.push("110fc0".into());
        false
    }
    async fn object_start_interpolation(&mut self, _: Datum, k: u32) {
        self.log.push(format!("ba350({k:x})"));
    }
    async fn unit_update_lipsync_state(&mut self, _: Datum) -> bool {
        self.log.push("10dc70".into());
        false
    }
    async fn unit_update_emotional_state(&mut self, _: Datum) -> bool {
        self.log.push("10eaf0".into());
        false
    }
}

/// A unit whose two blocks hold no channel: every channel none, the
/// animation block's names and the weapon slots none.
fn unit(h: &mut Host) -> Datum {
    let mut rec = ObjectRecord::with_core(0, 0, 0x600);
    rec.body_addr = 0x5000;
    rec.set_field(ObjectCore::PARENT, Datum::NONE);
    rec.set_field(ObjectCore::ANIMATION_MANAGER, AB as i16);
    rec.set_unit_field(UnitPart::CHANNELS_OFFSET, LIM as i16);
    rec.set_unit_field(UnitPart::RECORD_OFFSET, 0x5c0);
    rec.set_unit_field(UnitPart::WEAPONS, [Datum::NONE; 4]);
    for c in crate::anim_channels::block::CHANNELS.map(|c| AB + c).into_iter().chain(LIMITS_CHANNELS.map(|c| LIM + c)) {
        rec.set_body_u32(c, NONE);
        rec.set_body_u16(c + 6, 0xffff);
    }
    rec.set_body_u32(AB + block::TICKS, NONE);
    rec.set_body_u32(LIM + 0x2c, NONE);
    Datum(h.table.alloc(rec).expect("a free slot").raw())
}

fn rec(h: &mut Host, u: Datum) -> &mut ObjectRecord {
    super::rec_mut(&mut h.table, "test", u.raw())
}

#[test]
fn anim_reads_the_manager_channels() {
    let mut h = Host::default();
    let u = unit(&mut h);
    let r = rec(&mut h, u);
    // The channels block's second channel plays, the third is named but
    // held back, the first has no clip.
    let (c1, c2, c3) = (Channel(LIM + 0xdc), Channel(LIM + 0x9c), Channel(LIM + 0xbc));
    r.set_body_u8(LIM, 0x81);
    r.set_body_u32(c2.0, 0x1234);
    r.set_body_u16(c2.0 + 6, 3);
    r.set_body_u32(c2.0 + 8, 0x2222);
    r.set_body_u8(c2.0 + 0x12, 1);
    r.set_body_u32(c3.0, 0x5678);
    r.set_body_u16(c3.0 + 6, 4);
    r.set_body_u8(c3.0 + 0x12, 1);
    r.set_body_u8(c3.0 + 0x11, 8);
    r.set_body_u32(c1.0, 0x9abc);
    let c = Channels::read(r).expect("the body names its channels block");
    assert_eq!(c.flags, 0x81);
    assert!(!c.channels[0].plays && c.channels[0].name == 0x9abc, "the first: named, no clip");
    assert_eq!((c.channels[1].name, c.channels[1].definition, c.channels[1].live, c.channels[1].plays), (0x1234, 0x2222, true, true));
    assert!(c.channels[2].live && !c.channels[2].plays, "held back");
    r.set_unit_field(UnitPart::CHANNELS_OFFSET, -1);
    assert_eq!(Channels::read(r), None);
}

#[test]
fn a_unit_with_no_clip_restarts_its_names() {
    let mut h = Host::default();
    h.anim.gate = true;
    let u = unit(&mut h);
    h.anim.mem.insert(REQUEST, 0);
    h.anim.mem.insert(REQUEST + 4, 0);
    let did = block_on(animation_state(&mut h, u, REQUEST));
    assert!(did, "the gate answered yes");
    // No clip: the names changed against the block (its `+0x70` is zero),
    // so `1103a0` is asked, says no, and the restart starts the names.
    let a = IMAGE + 0x1116a1;
    assert_eq!(
        h.log,
        [
            "113910".to_string(),
            format!("1103a0({a:x},0)"),
            format!("10f430(401,{a:x},{a:x},{:x?})", [IMAGE + 0x111cff + 1, IMAGE + 0x111cfa + 1]),
            "10dc70".into(),
            "10eaf0".into(),
        ]
    );
}

#[test]
fn the_third_channel_steps_when_it_has_a_clip() {
    let mut h = Host::default();
    let u = unit(&mut h);
    h.anim.mem.insert(REQUEST, NONE);
    h.anim.mem.insert(REQUEST + 4, NONE);
    let r = rec(&mut h, u);
    let ch = Channel(LIM + 0xbc);
    r.set_body_u32(ch.0, 7);
    r.set_body_u16(ch.0 + 6, 1);
    r.set_body_u32(ch.0 + 8, 0x3333);
    r.set_body_u16(ch.0 + 0x14, 2);
    r.set_body_u16(ch.0 + 0x16, 9);
    r.set_body_u8(ch.0 + 0x11, 2);
    r.set_body_u8(ch.0 + 0x12, 1);
    // A tick count so `1c68c0` runs.
    r.set_body_u32(AB + block::TICKS, 5);
    let did = block_on(animation_state(&mut h, u, REQUEST));
    assert!(did, "the channel plays");
    let base = 0x5000 + LIM as u32 + 0xbc;
    let want = [
        format!("1c68c0({base:x},{:x},{:x})", 0x5000 + AB as u32, IMAGE + 0x111fa3 + 1),
        "e6a20(3333,2,9)".to_string(),
        "e6b00(3333,None)".to_string(),
        "110fc0".to_string(),
        format!("1c63f0({base:x})"),
        format!("ba350({:x})", IMAGE + 0x11200e + 1),
        "10dc70".to_string(),
        "10eaf0".to_string(),
    ];
    assert_eq!(h.log[h.log.len() - want.len()..], want);
}

#[test]
fn the_held_weapons_are_refreshed_one_tick_in_sixteen() {
    let mut h = Host::default();
    let u = unit(&mut h);
    h.anim.mem.insert(REQUEST, NONE);
    h.anim.mem.insert(REQUEST + 4, NONE);
    let r = rec(&mut h, u);
    r.set_unit_field(UnitPart::WEAPONS, [Datum(0x8001_0001), Datum::NONE, Datum(0x8002_0002), Datum::NONE]);
    // The first channel plays and nothing changed: the restart is not
    // asked, so the refresh is.
    let ch = Channel(AB);
    r.set_body_u32(ch.0, 3);
    r.set_body_u16(ch.0 + 6, 1);
    r.set_body_u32(AB + block::NAME_A, IMAGE + 0x1116a1);
    r.set_body_u32(AB + block::NAME_B, IMAGE + 0x1116a1);
    h.anim.state_yes = false;
    // The counter that makes `(counter ^ unit) & 15` zero once bumped.
    h.anim.counter = (u.raw() & 0xf).wrapping_sub(1);
    let _ = block_on(animation_state(&mut h, u, REQUEST));
    let weapons: Vec<&String> = h.log.iter().filter(|l| l.starts_with("1060a0")).collect();
    assert_eq!(weapons, ["1060a0(80010001)", "1060a0(80020002)"]);
    // One tick later the counter's low nibble no longer matches.
    h.log.clear();
    let _ = block_on(animation_state(&mut h, u, REQUEST));
    assert!(h.log.iter().all(|l| !l.starts_with("1060a0")));
}

/// `1cb710`'s second argument is the object `bf600` looks up in the objects
/// array: the unit's handle (`111650`'s first argument), never the request
/// record's address, which indexes past the array.
#[test]
fn the_first_channel_advance_hands_the_callback_the_unit() {
    let mut h = Host::default();
    let u = unit(&mut h);
    h.anim.mem.insert(REQUEST, NONE);
    h.anim.mem.insert(REQUEST + 4, NONE);
    let r = rec(&mut h, u);
    let first = block::CHANNELS[0] + AB;
    r.set_body_u32(first, 7);
    r.set_body_u16(first + 6, 1);
    let _ = block_on(animation_state(&mut h, u, REQUEST));
    let head = format!("1cb710({:x},[{:x}, {:x},", 0x5000 + AB as u32, IMAGE + 0x1117f7 + 1, u.raw());
    assert!(h.log.iter().any(|l| l.starts_with(&head)), "{:x?}", h.log);
}
