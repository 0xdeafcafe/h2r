//! The kernel by hand. The differential against the lifted `d7b80` is
//! `sim_bridge::sim_damage_appliers::instance`'s.

use std::collections::HashMap;

use sim_tags::formats::TagFormat;

use super::*;
use crate::damage_steps::DamageSteps;
use crate::damage_steps::fake::Fake as FakeStep;
use crate::lights::block_on;

const RECORD: u32 = 0x6000;
const FRAME: u32 = 0x7000;
const REPORT: u32 = 0x7100;
const HEADERS: u32 = 0x1000;
const BODIES: u32 = 0x2000;
const DEFS: u32 = 0x4000;
const INFO: u32 = 0x5000;

const A: Datum = Datum(0xe200_0001);
const B: Datum = Datum(0xe200_0002);

fn body_of(h: Datum) -> u32 {
    BODIES + (h.raw() & 0xffff) * 0x400
}

fn header_of(h: Datum) -> u32 {
    HEADERS + (h.raw() & 0xffff) * 12
}

fn def_of(tag: u32) -> u32 {
    DEFS + (tag & 0xffff) * 0x200
}

struct Fake {
    mem: HashMap<u32, u8>,
    mode: u8,
    scale: f32,
    byte: bool,
    infos: HashMap<u32, u32>,
    weight: f32,
    /// Bits a body-damage callee sets in the frame's flags.
    body_damage_flags: u32,
    calls: Vec<String>,
    /// The match's model, the registered damage steps and the format of every
    /// definition, for the branch.
    model: MovementModel,
    steps: DamageSteps,
    format: TagFormat,
    omnipotent: bool,
}

impl Fake {
    fn new() -> Self {
        let mut f = Fake {
            mem: HashMap::new(),
            mode: 0,
            scale: 1.0,
            byte: false,
            infos: HashMap::new(),
            weight: 1.0,
            body_damage_flags: 0,
            calls: Vec::new(),
            model: MovementModel::Halo2,
            steps: DamageSteps::default(),
            format: TagFormat::Halo2,
            omnipotent: false,
        };
        // The record: tag 1, no pending marker, no source.
        f.write_u32(RECORD, 1);
        f.write_u16(RECORD + rec::W7E, 0xffff);
        f.write_u16(RECORD + rec::WORD_10, 0xffff);
        // Objects: the body's tag is 2, whose definition links tag 3.
        for h in [A, B] {
            f.write_u32(header_of(h) + 8, body_of(h));
            f.write_u32(body_of(h) + body::TAG, 2);
            f.write_u32(body_of(h) + body::PARENT, u32::MAX);
            f.write_u32(body_of(h) + body::WORD_B4, u32::MAX);
        }
        f.write_u32(def_of(2) + def::LINK, 3);
        f
    }
}

impl InstanceHost for Fake {
    fn omnipotent(&self) -> bool {
        self.omnipotent
    }
    fn read_u8(&self, at: u32) -> u8 {
        self.mem.get(&at).copied().unwrap_or(0)
    }
    fn read_u16(&self, at: u32) -> u16 {
        u16::from(self.read_u8(at)) | u16::from(self.read_u8(at + 1)) << 8
    }
    fn read_u32(&self, at: u32) -> u32 {
        u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.mem.insert(at, v);
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.write_u8(at, v as u8);
        self.write_u8(at + 1, (v >> 8) as u8);
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.write_u16(at, v as u16);
        self.write_u16(at + 2, (v >> 16) as u16);
    }
    fn header(&self, h: Datum) -> u32 {
        header_of(h)
    }
    fn definition(&self, tag: u32) -> u32 {
        def_of(tag)
    }
    fn tag_table(&self) -> u32 {
        0x0012_0000
    }
    fn mode(&self) -> u8 {
        self.mode
    }
    fn info(&mut self, h: Datum) -> u32 {
        self.infos.get(&h.raw()).copied().unwrap_or(0)
    }
    fn frame(&self) -> u32 {
        FRAME
    }
    fn report(&self) -> u32 {
        REPORT
    }
    async fn scale(&mut self, _: u32, _: u32, _: Datum) -> (f32, bool) {
        self.calls.push("scale".into());
        (self.scale, self.byte)
    }
    async fn end_marker(&mut self, owner: u32, record_owner: u32, word: u32) {
        self.calls.push(format!("end_marker {owner:#x} {record_owner:#x} {word:#x}"));
    }
    async fn team_test(&mut self, ecx: u32, esi: u32) -> bool {
        self.calls.push(format!("team_test {ecx:#x} {esi:#x}"));
        true
    }
    async fn contact_test(&mut self, object: Datum, _: u32) -> bool {
        self.calls.push(format!("contact_test {:#x}", object.raw()));
        false
    }
    fn strike_steps(&self) -> Arc<DamageSteps> {
        Arc::new(self.steps.clone())
    }
    fn strike_model(&mut self) -> MovementModel {
        self.model
    }
    fn strike_data(&self, _: u32) -> MovementModel {
        MovementModel::of_format(self.format)
    }
    fn strike_aftermath(&mut self, victim: Datum, _: u32, _: u32, step: &dyn crate::damage_steps::DamageStep) {
        self.calls.push(format!("aftermath {:#x} {}", victim.raw(), step.model()));
    }
    async fn chain_weight(&mut self, object: Datum, next: Datum, _: u32) -> f32 {
        self.calls.push(format!("chain_weight {:#x} {:#x}", object.raw(), next.raw()));
        self.weight
    }
    async fn shield_depleted(&mut self, object: Datum) {
        self.calls.push(format!("shield_depleted {:#x}", object.raw()));
    }
    async fn deplete(&mut self, object: Datum, owner: u32, notify: u32) {
        self.calls.push(format!("deplete {:#x} {owner:#x} {notify:#x}", object.raw()));
    }
    async fn shield_damage(&mut self, object: Datum, _: u32, _: u32) {
        self.calls.push(format!("shield_damage {:#x}", object.raw()));
    }
    async fn notice(&mut self, _: u32, object: Datum) {
        self.calls.push(format!("notice {:#x}", object.raw()));
    }
    async fn apply(&mut self, _: u32, scale: f32, object: Datum) {
        self.calls.push(format!("apply {:#x} {scale}", object.raw()));
    }
    async fn body_damage(&mut self, object: Datum, _: u32, _: u32) {
        self.calls.push(format!("body_damage {:#x}", object.raw()));
        let f = self.read_u32(FRAME + frame::FLAGS);
        self.write_u32(FRAME + frame::FLAGS, f | self.body_damage_flags);
    }
    async fn parent_notice(&mut self, object: Datum) {
        self.calls.push(format!("parent_notice {:#x}", object.raw()));
    }
    async fn record_effect(&mut self, object: Datum, a: u32, b: u32) {
        self.calls.push(format!("record_effect {:#x} {a:#x} {b:#x}", object.raw()));
    }
    async fn build_report(&mut self, _: u32, object: Datum) {
        self.calls.push(format!("build_report {:#x}", object.raw()));
        self.write_u32(REPORT + 4, 0xff);
    }
    async fn apply_report(&mut self, object: Datum) {
        self.calls.push(format!("apply_report {:#x}", object.raw()));
    }
    async fn delete(&mut self, object: Datum) {
        self.calls.push(format!("delete {:#x}", object.raw()));
    }
}

fn run(f: &mut Fake, object: Datum) {
    let args = InstanceArgs { marker: 0xffff, ..InstanceArgs::default() };
    block_on(instance(f, &InstanceTuning::RETAIL, &InstanceLimits::RETAIL, RECORD, object, args));
}

/// The victim `A` with a damage information, a live shield and a unit's
/// type, the record's flags as given and its byte `+68` set.
fn with_info(f: &mut Fake, record_flags: u32) {
    f.infos.insert(A.raw(), INFO);
    f.write_u32(RECORD + rec::FLAGS, record_flags);
    f.write_u8(RECORD + rec::BYTE_68, 1);
    f.write_u32(body_of(A) + body::SHIELD, 1.0f32.to_bits());
    f.write_u8(header_of(A) + 3, 1);
}

#[test]
fn a_parent_chain_is_applied_root_first_each_link_reported() {
    let mut f = Fake::new();
    f.write_u32(body_of(A) + body::PARENT, B.raw());
    run(&mut f, A);
    assert_eq!(f.calls, ["scale", "build_report 0xe2000002", "apply_report 0xe2000002", "build_report 0xe2000001", "apply_report 0xe2000001"]);
}

#[test]
fn a_record_with_flag_bit_0_stops_at_the_object() {
    let mut f = Fake::new();
    f.write_u32(body_of(A) + body::PARENT, B.raw());
    f.write_u32(RECORD + rec::FLAGS, 1);
    run(&mut f, A);
    assert_eq!(f.calls, ["scale", "build_report 0xe2000001", "apply_report 0xe2000001"]);
}

#[test]
fn an_object_with_information_is_shielded_noticed_applied_and_damaged() {
    let mut f = Fake::new();
    with_info(&mut f, 1);
    run(&mut f, A);
    assert_eq!(
        f.calls,
        ["scale", "shield_damage 0xe2000001", "notice 0xe2000001", "apply 0xe2000001 1", "body_damage 0xe2000001", "build_report 0xe2000001", "apply_report 0xe2000001"]
    );
    assert_eq!(f.read_u32(body_of(A) + body::W_C4), 0);
}

#[test]
fn a_report_with_bit_2_depletes_the_shield_and_the_notify_is_the_inverted_bit_7() {
    let mut f = Fake::new();
    with_info(&mut f, 5);
    run(&mut f, A);
    assert_eq!(f.calls[0], "scale");
    assert_eq!(f.calls[1], "shield_depleted 0xe2000001");
    assert_eq!(f.calls[2], format!("deplete 0xe2000001 {:#x} 0x1", RECORD + rec::OWNER));
    assert_eq!(f.read_u32(FRAME + frame::FLAGS) & flag::DEPLETED, flag::DEPLETED);

    let mut f = Fake::new();
    with_info(&mut f, 5 | 0x80);
    run(&mut f, A);
    assert_eq!(f.calls[2], format!("deplete 0xe2000001 {:#x} 0x0", RECORD + rec::OWNER));
}

/// A record from a player (its owner word is a handle) that does not itself ask for the depletion.
fn from_a_player(f: &mut Fake) {
    with_info(f, 1);
    f.write_u32(RECORD + rec::OWNER, 0xe000_0000);
}

#[test]
fn the_omnipotent_cheat_depletes_what_a_player_hits_and_off_is_retail() {
    let mut f = Fake::new();
    f.omnipotent = true;
    from_a_player(&mut f);
    run(&mut f, A);
    assert_eq!(f.calls[1], "shield_depleted 0xe2000001");
    assert_eq!(f.calls[2], format!("deplete 0xe2000001 {:#x} 0x1", RECORD + rec::OWNER));
    assert_eq!(f.read_u32(FRAME + frame::FLAGS) & flag::DEPLETED, flag::DEPLETED);

    let mut f = Fake::new();
    from_a_player(&mut f);
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("shield_depleted")));
}

#[test]
fn the_omnipotent_cheat_leaves_damage_with_no_player_behind_it_alone() {
    let mut f = Fake::new();
    f.omnipotent = true;
    from_a_player(&mut f);
    f.write_u32(RECORD + rec::OWNER, u32::MAX);
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("shield_depleted")));
}

#[test]
fn the_omnipotent_cheat_does_not_kill_what_cannot_die() {
    let mut f = Fake::new();
    f.omnipotent = true;
    from_a_player(&mut f);
    f.write_u16(body_of(A) + body::FLAGS, body::CANNOT_DIE);
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("shield_depleted")));
}

#[test]
fn the_silent_mode_clears_the_report_bit_and_deletes_nothing() {
    let mut f = Fake::new();
    with_info(&mut f, 1);
    f.mode = MODE_SILENT;
    f.body_damage_flags = flag::DELETE;
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("notice") || c.starts_with("delete")), "{:?}", f.calls);
    assert_eq!(f.read_u32(REPORT + 4), 0xfe);
}

#[test]
fn a_flag_the_callees_set_deletes_the_object_after_the_report() {
    let mut f = Fake::new();
    with_info(&mut f, 1);
    f.body_damage_flags = flag::DELETE;
    run(&mut f, A);
    assert_eq!(f.calls.last().unwrap(), "delete 0xe2000001");
    assert_eq!(f.calls[f.calls.len() - 2], "apply_report 0xe2000001");
}

#[test]
fn a_nan_scale_with_nothing_else_to_apply_skips_the_apply_steps() {
    let mut f = Fake::new();
    with_info(&mut f, 1);
    f.write_u8(RECORD + rec::BYTE_68, 0);
    f.scale = f32::NAN;
    run(&mut f, A);
    assert_eq!(f.calls, ["scale", "build_report 0xe2000001", "apply_report 0xe2000001"]);
}

#[test]
fn the_chain_weight_scales_the_amount_of_the_next_link_down() {
    let mut f = Fake::new();
    f.write_u32(body_of(A) + body::PARENT, B.raw());
    f.infos.insert(A.raw(), INFO);
    f.write_u32(RECORD + rec::FLAGS, 0x100);
    f.write_u8(RECORD + rec::BYTE_68, 1);
    f.weight = 0.5;
    run(&mut f, A);
    assert_eq!(
        f.calls,
        [
            "scale",
            "build_report 0xe2000002",
            "apply_report 0xe2000002",
            "chain_weight 0xe2000001 0xe2000002",
            "apply 0xe2000001 0.5",
            "body_damage 0xe2000001",
            "build_report 0xe2000001",
            "apply_report 0xe2000001"
        ]
    );
}

#[test]
fn the_pending_marker_ends_for_a_unit() {
    let mut f = Fake::new();
    f.write_u16(RECORD + rec::W7E, 0x0123);
    f.write_u32(RECORD + rec::OWNER, 0xe300_0009);
    f.write_u32(body_of(A) + body::MARKER_OWNER, 0xe400_0001);
    run(&mut f, A);
    assert_eq!(f.calls[1], "end_marker 0xe4000001 0xe3000009 0x123");
    assert_eq!(f.read_u16(RECORD + rec::W7E), 0xffff);
}

#[test]
#[should_panic(expected = "damage instance: more than")]
fn a_parent_chain_past_the_limit_is_a_named_panic() {
    let mut f = Fake::new();
    // B's parent is A: a loop no retail tree has.
    f.write_u32(body_of(A) + body::PARENT, B.raw());
    f.write_u32(body_of(B) + body::PARENT, A.raw());
    run(&mut f, A);
}

/// A Halo 3 match whose victim `A` is a biped in Halo 3's format, with a step
/// registered that claims it.
fn routed(f: &mut Fake) {
    with_info(f, 1);
    f.model = MovementModel::Halo3;
    f.format = TagFormat::Halo3;
    f.steps.register(Arc::new(FakeStep { model: MovementModel::Halo3 }));
    // Halo 1 and Halo 2 have nothing after the hit.
    f.steps.insert(MovementModel::Halo1, crate::bridge::Entry::Off);
    f.steps.insert(MovementModel::Halo2, crate::bridge::Entry::Off);
    f.write_u8(body_of(A) + body::KIND, 0);
}

#[test]
fn a_claimed_biped_takes_halo_2s_shield_and_body_damage_then_the_steps_aftermath() {
    let mut f = Fake::new();
    routed(&mut f);
    run(&mut f, A);
    assert_eq!(
        f.calls,
        [
            "scale",
            "shield_damage 0xe2000001",
            "notice 0xe2000001",
            "apply 0xe2000001 1",
            "body_damage 0xe2000001",
            "aftermath 0xe2000001 halo3",
            "build_report 0xe2000001",
            "apply_report 0xe2000001"
        ]
    );
}

#[test]
fn a_hit_that_skips_the_shield_still_leaves_the_aftermath_of_the_body() {
    // Halo 2's gates (the record's bit 5 here: the shield is skipped) are the
    // instance's; the body still takes the hit, and the aftermath follows it.
    let mut f = Fake::new();
    routed(&mut f);
    f.write_u32(RECORD + rec::FLAGS, 1 | 0x20);
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("shield_damage")), "{:?}", f.calls);
    let body = f.calls.iter().position(|c| c == "body_damage 0xe2000001").expect("the body damage");
    assert_eq!(f.calls[body + 1], "aftermath 0xe2000001 halo3", "{:?}", f.calls);
}

#[test]
fn the_aftermath_runs_only_when_the_match_the_kind_and_the_format_say_so() {
    // Each of these is Halo 2's damage with nothing after it.
    let cases: [(&str, fn(&mut Fake)); 4] = [
        ("a Halo 2 match", |f| f.model = MovementModel::Halo2),
        ("a Halo 1 match", |f| f.model = MovementModel::Halo1),
        ("a vehicle", |f| f.write_u8(body_of(A) + body::KIND, 1)),
        ("a Halo 2 definition", |f| f.format = TagFormat::Halo2),
    ];
    for (what, make) in cases {
        let mut f = Fake::new();
        routed(&mut f);
        make(&mut f);
        run(&mut f, A);
        assert_eq!(
            f.calls,
            ["scale", "shield_damage 0xe2000001", "notice 0xe2000001", "apply 0xe2000001 1", "body_damage 0xe2000001", "build_report 0xe2000001", "apply_report 0xe2000001"],
            "{what}"
        );
    }
}
