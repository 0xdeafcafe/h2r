//! The kernel by hand. The differential against the lifted `d9640` is
//! `sim_bridge::sim_damage_appliers::report`'s.

use super::*;
use crate::lights::block_on;
use std::collections::HashMap;

const OBJECT: Datum = Datum(0xe200_0001);
const SOURCE: Datum = Datum(0xe200_0002);

struct Fake {
    report: Report,
    flags: u32,
    u8s: HashMap<u32, u8>,
    u16s: HashMap<u32, u16>,
    u32s: HashMap<u32, u32>,
    f32s: HashMap<u32, f32>,
    body_scale: f32,
    effect_scale: f32,
    effect_flags: u8,
    mode_word: u32,
    mode_byte: u8,
    peer: u32,
    owner: u32,
    calls: Vec<String>,
}

impl Fake {
    fn new() -> Self {
        Fake {
            report: Report {
                byte0: 0,
                param: u32::MAX,
                source: Datum::NONE,
                word14: 0,
                direction: [1.0, 0.0, 0.0],
                f34: 0.0,
                word40: -7,
                f44: 0.0,
                f48: 0.0,
            },
            flags: 0,
            u8s: HashMap::new(),
            u16s: HashMap::new(),
            u32s: HashMap::new(),
            f32s: HashMap::new(),
            body_scale: 0.0,
            effect_scale: 1.0,
            effect_flags: 0,
            mode_word: 0,
            mode_byte: 0,
            peer: 0,
            owner: u32::MAX,
            calls: vec![],
        }
    }
}

impl ReportHost for Fake {
    fn report(&self) -> Report {
        self.report
    }
    fn flags(&self) -> u32 {
        self.flags
    }
    fn body_u8(&self, at: u32) -> u8 {
        *self.u8s.get(&at).unwrap_or(&0)
    }
    fn body_u16(&self, at: u32) -> u16 {
        *self.u16s.get(&at).unwrap_or(&0)
    }
    fn body_u32(&self, at: u32) -> u32 {
        *self.u32s.get(&at).unwrap_or(&0)
    }
    fn body_f32(&self, at: u32) -> f32 {
        *self.f32s.get(&at).unwrap_or(&0.0)
    }
    fn set_body_u8(&mut self, at: u32, v: u8) {
        self.u8s.insert(at, v);
    }
    fn set_body_u16(&mut self, at: u32, v: u16) {
        self.u16s.insert(at, v);
    }
    fn set_body_u32(&mut self, at: u32, v: u32) {
        self.u32s.insert(at, v);
    }
    fn set_body_f32(&mut self, at: u32, v: f32) {
        self.f32s.insert(at, v);
    }
    fn body_scale(&self) -> f32 {
        self.body_scale
    }
    fn effect_scale(&self) -> f32 {
        self.effect_scale
    }
    fn effect_flags(&self) -> u8 {
        self.effect_flags
    }
    fn peer_slot(&self, _: u32) -> u32 {
        0
    }
    fn peer_bonus(&self, _: u32) -> f32 {
        0.0
    }
    fn set_peer_bonus(&mut self, _: u32, _: f32) {}
    fn mode_word(&self) -> u32 {
        self.mode_word
    }
    fn mode_byte(&self) -> u8 {
        self.mode_byte
    }
    fn setting_e4(&self) -> bool {
        false
    }
    fn setting_e6(&self) -> bool {
        false
    }
    async fn lookup(&mut self, _: Datum) -> u32 {
        self.peer
    }
    async fn owner_of(&mut self, _: Datum) -> u32 {
        self.owner
    }
    async fn notify_owner(&mut self, o: u32, _: Datum) {
        self.calls.push(format!("notify {o:#x}"));
    }
    async fn normalize(&mut self, v: [f32; 3]) -> [f32; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }
    async fn impulse_0(&mut self, _: Datum, _: [f32; 3]) {
        self.calls.push("impulse 0".into());
    }
    async fn impulse_1(&mut self, _: Datum, arg: i32, _: [f32; 3]) {
        self.calls.push(format!("impulse 1 {arg}"));
    }
    async fn impulse_2(&mut self, _: Datum, _: [f32; 3], test: bool) {
        self.calls.push(format!("impulse 2 {test}"));
    }
    async fn impulse_3(&mut self, _: Datum, _: [f32; 3]) {
        self.calls.push("impulse 3".into());
    }
    async fn impulse_4(&mut self, _: Datum, _: [f32; 3]) {
        self.calls.push("impulse 4".into());
    }
    async fn event_list(&mut self) -> u32 {
        self.calls.push("event list".into());
        1
    }
    async fn event(&mut self, _: u32, _: Datum, _: &Report) {
        self.calls.push("event".into());
    }
    async fn table_has(&mut self, _: u32) -> u32 {
        0
    }
    async fn table_apply(&mut self, _: u32, _: u8, _: Datum) {}
    async fn contact(&mut self, _: Datum) {
        self.calls.push("contact".into());
    }
    async fn destroyed(&mut self, _: Datum) {
        self.calls.push("destroyed".into());
    }
    async fn finish(&mut self, _: Datum) -> u32 {
        self.calls.push("finish".into());
        0xf1f1
    }
}

#[test]
fn healing_is_held_at_one_and_clears_the_byte() {
    let mut h = Fake::new();
    h.report.f44 = 0.75;
    h.f32s.insert(body::HEAL_B, 0.5);
    h.f32s.insert(body::HEAL_A, 0.1);
    h.u8s.insert(body::CLEAR_B, 9);
    // Not a unit type (bits 0 and 1), which retail also calls `ca0b0` for.
    h.u8s.insert(body::KIND, 5);
    assert_eq!(block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT)), 0xf1f1);
    assert_eq!(h.f32s[&body::HEAL_B], 1.0);
    assert!((h.f32s[&body::HEAL_A] - 0.85).abs() < 1e-6);
    assert_eq!(h.u8s[&body::CLEAR_B], 0);
    assert_eq!(h.calls, ["finish"]);
}

#[test]
fn a_tiny_heal_is_ignored_unless_the_flag_forces_one() {
    let mut h = Fake::new();
    h.report.f44 = 1e-5;
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert!(h.f32s.is_empty());
    let mut h = Fake::new();
    h.flags = flag::HEAL;
    h.report.f44 = 1e-5;
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert_eq!(h.f32s[&body::HEAL_B], 1.0);
}

#[test]
fn the_owner_is_told_for_kind_0x14() {
    let mut h = Fake::new();
    h.flags = flag::HEAL;
    h.report.source = SOURCE;
    h.report.byte0 = 0x54;
    h.peer = 5;
    h.owner = 0xe200_0009;
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert_eq!(h.calls[0], "notify 0xe2000009");
}

#[test]
fn the_impulse_routes_by_type_and_the_point_flag() {
    for (kind, point, want) in [
        (0u8, false, "impulse 0"),
        (1, false, "impulse 1 -7"),
        (1, true, "impulse 1 -1"),
        (7, true, "impulse 1 -1"),
        (3, false, "impulse 2 false"),
        (5, false, "impulse 3"),
        (12, false, "impulse 4"),
    ] {
        let mut h = Fake::new();
        h.flags = flag::IMPULSE | if point { flag::POINT_GIVEN } else { 0 };
        h.body_scale = 1.0;
        h.u8s.insert(body::KIND, kind);
        h.mode_byte = MODE_SILENT;
        block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
        assert_eq!(h.calls[0], want, "type {kind}");
    }
}

#[test]
fn the_floor_stops_a_weak_impulse_for_the_floor_kinds_only() {
    // The scale is above the first threshold but not above 0.3.
    let mut h = Fake::new();
    h.flags = flag::IMPULSE;
    h.body_scale = 0.2;
    h.u8s.insert(body::KIND, 0);
    h.mode_byte = MODE_SILENT;
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert!(!h.calls.iter().any(|c| c.starts_with("impulse")));
    let mut h = Fake::new();
    h.flags = flag::IMPULSE;
    h.body_scale = 0.2;
    h.u8s.insert(body::KIND, 5);
    h.mode_byte = MODE_SILENT;
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert!(h.calls.iter().any(|c| c == "impulse 3"));
}

#[test]
fn the_tail_runs_the_event_contact_and_destruction() {
    let mut h = Fake::new();
    h.flags = flag::HEAL | flag::DESTROY;
    h.u8s.insert(body::KIND, 1);
    block_on(report(&mut h, &ReportTuning::RETAIL, OBJECT));
    assert_eq!(h.calls, ["event list", "event list", "event", "contact", "destroyed", "finish"]);
}
