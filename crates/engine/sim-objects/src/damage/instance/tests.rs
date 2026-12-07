//! The kernel by hand. The differential against the lifted `d7b80` is
//! `sim_bridge::sim_damage_appliers::instance`'s.

use std::collections::HashMap;

use super::*;
use crate::damage_steps::fake::{Fake as FakeStep, NoTags};
use crate::damage_steps::{Applied, DamageSteps, Phase, Vitals};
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
    /// What `strike_scales` answers.
    scales: crate::damage_steps::Scales,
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
            scales: Default::default(),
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
    fn strike_format(&self, _: u32) -> TagFormat {
        self.format
    }
    fn strike_tags(&self) -> Option<&dyn TagBytes> {
        Some(&NoTags)
    }
    fn strike_scales(&mut self, body_at: u32) -> crate::damage_steps::Scales {
        // Only the victim's body is asked about.
        assert_eq!(body_at, body_of(A));
        self.scales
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
/// registered that answers the hit below.
fn routed(f: &mut Fake) -> Applied {
    with_info(f, 1);
    f.model = MovementModel::Halo3;
    f.format = TagFormat::Halo3;
    let hit = Applied {
        vitals: Vitals { body: 0.5, shield: 0.25, body_stun: 4, shield_stun: 6 },
        shield_removed: 0.75,
        body_hit: 0.5,
        body_removed: 0.25,
        remaining: 0.125,
        shield_depleted: true,
        shield_lock: false,
        killed: true,
    };
    f.steps.register(Arc::new(FakeStep { model: MovementModel::Halo3, applied: hit, shield: Phase::Idle, body: Phase::Idle }));
    f.write_u8(body_of(A) + body::KIND, 0);
    hit
}

#[test]
fn a_claimed_biped_has_its_shield_and_body_split_by_the_registered_step() {
    let mut f = Fake::new();
    routed(&mut f);
    run(&mut f, A);
    // Halo 2's shield and body damage never run; the sections' apply and the
    // notice still do, and the step's depletion is Halo 2's.
    assert_eq!(
        f.calls,
        [
            "scale",
            "notice 0xe2000001",
            "apply 0xe2000001 1",
            "shield_depleted 0xe2000001",
            "parent_notice 0xe2000001",
            "build_report 0xe2000001",
            "apply_report 0xe2000001"
        ]
    );
    let b = body_of(A);
    assert_eq!((f.read_u32(b + body::F_EC), f.read_u32(b + body::F_F0)), (0.5f32.to_bits(), 0.25f32.to_bits()));
    assert_eq!((f.read_u16(b + body::BODY_STUN), f.read_u16(b + body::SHIELD_STUN)), (4, 6));
    // The kill is pending for the update to deplete.
    assert_eq!(f.read_u16(b + body::FLAGS) & body_flag::PENDING_KILL, body_flag::PENDING_KILL);
    // The frame's three floats carry the shares.
    assert_eq!((f.read_u32(FRAME + frame::OUT_A), f.read_u32(FRAME + frame::OUT_B)), (0.75f32.to_bits(), 0.5f32.to_bits()));
    // The body's loss and what is left of the amount.
    assert_eq!((f.read_u32(FRAME + frame::OUT_C), f.read_u32(FRAME + frame::SCALE)), (0.25f32.to_bits(), 0.125f32.to_bits()));
}

#[test]
fn a_hit_that_skips_the_shield_still_reaches_the_step_for_the_body() {
    // Halo 2's gates (the record's bit 5 here: the shield is skipped) are the
    // instance's; the step is told which of the two take the hit, and the
    // fixed answer still ends the shield.
    let mut f = Fake::new();
    routed(&mut f);
    f.write_u32(RECORD + rec::FLAGS, 1 | 0x20);
    run(&mut f, A);
    assert!(!f.calls.iter().any(|c| c.starts_with("shield_damage") || c.starts_with("body_damage")), "{:?}", f.calls);
    assert!(f.calls.contains(&"shield_depleted 0xe2000001".to_string()), "{:?}", f.calls);
}

#[test]
fn the_step_is_only_asked_when_the_match_the_kind_and_the_format_say_so() {
    // Each of these is Halo 2's maths, unchanged.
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

/// A registered step that keeps the last hit it was told and answers a
/// fixed one.
struct Spy {
    applied: Applied,
    seen: Arc<std::sync::Mutex<Option<crate::damage_steps::Strike>>>,
}

/// A registered step that keeps the scales its strike carried.
struct ScaleSpy(std::sync::Arc<std::sync::Mutex<Option<crate::damage_steps::Scales>>>);

impl crate::damage_steps::DamageStep for Spy {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }
    fn serves(&self, kind: crate::movement::Kind) -> bool {
        kind == crate::movement::Kind::Biped
    }
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo3
    }
    fn apply(&self, _: &dyn TagBytes, strike: &crate::damage_steps::Strike, _: Vitals) -> Result<Applied, crate::damage_steps::Unported> {
        *self.seen.lock().unwrap() = Some(*strike);
        Ok(self.applied)
    }
    fn recharge(&self, _: &dyn TagBytes, _: &crate::damage_steps::Tick, _: Vitals) -> Result<crate::damage_steps::Recharged, crate::damage_steps::Unported> {
        Err("unused")
    }
}

impl crate::damage_steps::DamageStep for ScaleSpy {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }
    fn serves(&self, kind: crate::movement::Kind) -> bool {
        kind == crate::movement::Kind::Biped
    }
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo3
    }
    fn apply(&self, _: &dyn TagBytes, strike: &crate::damage_steps::Strike, _: Vitals) -> Result<Applied, crate::damage_steps::Unported> {
        *self.0.lock().unwrap() = Some(strike.scales);
        Ok(FakeStep::NO_HIT)
    }
    fn recharge(&self, _: &dyn TagBytes, _: &crate::damage_steps::Tick, _: Vitals) -> Result<crate::damage_steps::Recharged, crate::damage_steps::Unported> {
        Err("unused")
    }
}

#[test]
fn the_step_is_told_the_records_hit_material_and_the_depletion_in_progress() {
    let mut f = Fake::new();
    let hit = routed(&mut f);
    let seen = Arc::new(std::sync::Mutex::new(None));
    f.steps = DamageSteps::default();
    f.steps.register(Arc::new(Spy { applied: hit, seen: seen.clone() }));
    // The chain loop copies the section's or marker's word into `+7c`; the
    // record's word at the time of the hit is what the step reads.
    f.write_u16(body_of(A) + body::FLAGS, body_flag::SHIELD_EFFECT);
    f.write_u16(INFO + info::WORD_CE, 7);
    run(&mut f, A);
    let strike = seen.lock().unwrap().expect("the step ran");
    assert!(strike.shield_down);
    assert_eq!(strike.material, 7);
}

#[test]
fn a_depletion_that_asks_for_the_lock_holds_the_shield_stun_at_its_cap() {
    let mut f = Fake::new();
    let hit = routed(&mut f);
    f.steps = DamageSteps::default();
    f.steps.register(Arc::new(FakeStep {
        model: MovementModel::Halo3,
        applied: Applied { shield_lock: true, ..hit },
        shield: Phase::Idle,
        body: Phase::Idle,
    }));
    run(&mut f, A);
    assert_eq!(f.read_u16(body_of(A) + body::SHIELD_STUN), SHIELD_LOCK);
    // Without the lock the step's own stun stays.
    let mut g = Fake::new();
    routed(&mut g);
    run(&mut g, A);
    assert_eq!(g.read_u16(body_of(A) + body::SHIELD_STUN), 6);
}

#[test]
fn the_registered_step_is_handed_the_hosts_scales_for_the_victim() {
    let mut f = Fake::new();
    with_info(&mut f, 1);
    f.model = MovementModel::Halo3;
    f.format = TagFormat::Halo3;
    f.write_u8(body_of(A) + body::KIND, 0);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    f.steps.register(Arc::new(ScaleSpy(seen.clone())));
    f.scales = crate::player_traits::PlayerTraits { health: 2.0, shield: 1.5, ..Default::default() }.scales();
    run(&mut f, A);
    let got = seen.lock().unwrap().expect("the step ran");
    assert_eq!((got.resistance, got.shield_cap, got.shield), (Some(2.0), Some(1.5), 1.0));
}
