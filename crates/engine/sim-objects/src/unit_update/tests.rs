//! The unit systems over a synthetic table and a recording host. Every
//! value is invented for the test.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use guest_layout::Datum;

use super::*;
use crate::kinds::biped::BipedPart;
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

/// Runs a future whose host never waits: every callout answers at once.
pub(super) fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("a recording host answers every callout at once"),
    }
}

#[derive(Default)]
pub(super) struct Host {
    /// The flags word every seat answers; `None` is a seat that allows exit
    /// and detach.
    seat_word: Option<u32>,
    pub(super) anim: super::anim_tests::AnimState,
    pub(super) log: Vec<String>,
    pub(super) table: ObjectTable,
    dt: f32,
    blend_rate: f32,
    assassins: bool,
    friendly: bool,
    weapon_yes: bool,
    rates: [f32; 5],
    campaign: bool,
    /// A feature kept the guest's light body (`light_guest` answers true).
    guest_light: bool,
    unpowered: bool,
    seat_seconds: Vec<f32>,
    mode: u32,
    phase: u8,
    frame: Option<ControlFrame>,
    view: bool,
    player_flag: bool,
    envy: bool,
    paused: bool,
    player_team: i16,
    actor_team: i16,
    /// Seats the vehicle definition marks.
    primary: Vec<i16>,
    def_flags: u32,
    time: u32,
    zoom_in: u32,
    zoom_out: u32,
    zoom_levels: i32,
    ready: bool,
    link_names: Option<[u32; 5]>,
    /// The state `10f720` answers: 0 none, 1 or 2 (the marker the graph
    /// gives is picked to make it so with a zeroed channel time).
    link_value: u32,
    /// The flags word `weapon_def_flags` answers.
    weapon_flags_word: u32,
    pg_flag: bool,
    ramp: [f32; 4],
    /// The grenade registry, format and model the grenade seam answers;
    /// none is Halo 2's two slots.
    grenade_steps: Option<std::sync::Arc<crate::grenade_steps::GrenadeSteps>>,
    grenade_format: Option<sim_tags::formats::TagFormat>,
    grenade_model: Option<crate::movement::MovementModel>,
    /// The detach seam: the path of every definition, the
    /// turret's rounds, and what the apply was given.
    path: Option<String>,
    ammo: crate::detach_rules::Ammo,
    applied: Vec<(Datum, Datum, crate::detach_rules::Detach)>,
    exits: Vec<Datum>,
}

impl UnitHost for Host {
    fn table(&self) -> &ObjectTable {
        &self.table
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        &mut self.table
    }
    fn tick_seconds(&self) -> f32 {
        self.dt
    }
    fn tag_path(&self, _: Datum) -> Option<String> {
        self.path.clone()
    }
    fn turret_ammo(&self, _: Datum) -> crate::detach_rules::Ammo {
        self.ammo
    }
    async fn exit_request(&mut self, unit: Datum) {
        self.exits.push(unit);
    }
    async fn detach_apply(&mut self, unit: Datum, vehicle: Datum, d: &crate::detach_rules::Detach) {
        self.applied.push((unit, vehicle, d.clone()));
    }
    fn assassins(&self) -> bool {
        self.assassins
    }
    fn player_team(&self, _: Datum) -> i16 {
        self.player_team
    }
    fn actor_team(&self, _: Datum) -> i16 {
        self.actor_team
    }
    fn seat_is_primary(&self, _: Datum, seat: i16) -> bool {
        self.primary.contains(&seat)
    }
    fn camo_blend_rate(&self) -> f32 {
        self.blend_rate
    }
    fn camo_event_flags(&self) -> u32 {
        0x80_0000
    }
    fn tick_rate(&self) -> i16 {
        30
    }
    fn campaign(&self) -> bool {
        self.campaign
    }
    fn player_flag(&self, _: Datum) -> bool {
        self.player_flag
    }
    fn envy(&self) -> bool {
        self.envy
    }
    fn paused(&self) -> bool {
        self.paused
    }
    fn unit_unpowered(&self, _: Datum) -> bool {
        self.unpowered
    }
    fn powered_seats(&self, _: Datum) -> Vec<f32> {
        self.seat_seconds.clone()
    }
    fn game_mode(&self) -> u32 {
        self.mode
    }
    fn game_phase(&self) -> u8 {
        self.phase
    }
    fn seat_flags(&self, _: Datum, _: i16) -> u32 {
        self.seat_word.unwrap_or(crate::seat_ext::ALLOWS_EXIT_AND_DETACH)
    }
    fn link_names(&self) -> [u32; 5] {
        self.link_names.unwrap_or([0xdead; 5])
    }
    fn ramp_limits(&self) -> (f32, f32) {
        (3.0, 1.0)
    }
    fn landing_seconds(&self) -> f32 {
        0.5
    }
    fn blend_weights(&self, reset: bool) -> (f32, f32) {
        if reset { (0.5, 0.5) } else { (0.75, 0.25) }
    }
    fn light_timer(&self) -> f32 {
        5.0
    }
    fn light_on_scale(&self) -> f32 {
        0.25
    }
    fn light_off_scale(&self) -> f32 {
        0.5
    }
    fn dialogue_scale(&self) -> f32 {
        0.1
    }
    fn dialogue_step(&self) -> (f32, f32) {
        (-0.5, 0.25)
    }
    fn vector_a4(&self) -> [f32; 3] {
        [1.5, 2.5, 3.5]
    }
    fn vector_a8(&self) -> [f32; 3] {
        [4.0, 5.0, 6.0]
    }
    fn rate_scale(&self) -> f32 {
        1.0
    }
    fn small(&self) -> f32 {
        0.001
    }
    fn player_globals_flag(&self) -> bool {
        self.pg_flag
    }
    fn driver_names(&self) -> (u32, u32) {
        (0xa1, 0xa2)
    }
    fn gunner_names(&self) -> (u32, u32) {
        (0xb1, 0xb2)
    }
    fn unit_ramp(&self, _: Datum) -> [f32; 4] {
        self.ramp
    }
    fn game_time(&self) -> u32 {
        self.time
    }
    fn grenade_steps(&self) -> std::sync::Arc<crate::grenade_steps::GrenadeSteps> {
        self.grenade_steps.clone().unwrap_or_default()
    }
    fn grenade_model(&mut self) -> crate::movement::MovementModel {
        self.grenade_model.unwrap_or(crate::movement::MovementModel::Halo2)
    }
    fn grenade_format(&self) -> sim_tags::formats::TagFormat {
        self.grenade_format.unwrap_or(sim_tags::formats::TagFormat::Halo2)
    }
    fn unit_def_flags(&self, _: Datum) -> u32 {
        self.def_flags
    }
    fn zoom_sound(&self, _: Option<Datum>, zoom_out: bool) -> ZoomSound {
        if zoom_out {
            ZoomSound { sound: Datum(self.zoom_out), levels: 0 }
        } else {
            ZoomSound { sound: Datum(self.zoom_in), levels: self.zoom_levels }
        }
    }
    async fn control_read(&mut self, _: Datum) {
        self.log.push("control_read".into());
    }
    async fn seat_facing(&mut self, unit: Datum) {
        self.log.push("seat_facing".into());
        rec_mut(&mut self.table, "test", unit.raw()).set_unit_field(UnitPart::DESIRED_FACING, [7.0, 8.0, 9.0]);
    }
    async fn animation_marker(&mut self, _: Datum, _: u32, _: bool) -> i16 {
        self.log.push("link_state".into());
        // A zeroed channel time rounds to 0: a marker of -1 answers 0, 0
        // answers 1 and 1 answers 2.
        i16::try_from(self.link_value).expect("a small state") - 1
    }
    fn link_phase_scales(&self) -> (f32, f32) {
        (1.0, 1.0)
    }
    fn stance_names(&self) -> (u32, u32) {
        (0xc1, 0xc2)
    }
    async fn channel_step(&mut self, _: Datum, up: bool) {
        self.log.push(if up { "113d60" } else { "113d20" }.into());
    }
    fn weapon_def_flags(&self, _: Datum) -> u32 {
        self.weapon_flags_word
    }
    fn delay_effect(&self) -> Datum {
        Datum::NONE
    }
    async fn delay_notice(&mut self, _: Datum, effect: Datum) {
        self.log.push(format!("delay_notice({:x})", effect.raw()));
    }
    async fn weapon_ready(&mut self, _: Datum) -> bool {
        self.log.push("ready".into());
        self.ready
    }
    async fn play_zoom_sound(&mut self, _: Datum, sound: Datum, fraction: f32) {
        self.log.push(format!("zoom({:x},{fraction})", sound.raw()));
    }
    async fn weapon_flags(&mut self, weapon: Datum, flags: u16, value: f32) {
        self.log.push(format!("weapon_flags({:x},{flags:x},{value})", weapon.raw()));
    }
    async fn injury(&mut self, _: Datum, word: u16, amount: u32, source: Datum) {
        self.log.push(format!("injury({word},{amount:x},{:x})", source.raw()));
    }
    async fn weapon_test(&mut self, weapon: Datum) -> bool {
        self.log.push(format!("weapon({:x})", weapon.raw()));
        self.weapon_yes
    }
    async fn friendly_to_player(&mut self, team: i16) -> bool {
        self.log.push(format!("friendly({team})"));
        self.friendly
    }
    async fn entity_event(&mut self, entity: u32, flags: u32) {
        self.log.push(format!("event({entity},{flags:x})"));
    }
    async fn light_guest(&mut self, _: Datum) -> bool {
        if self.guest_light {
            self.log.push("light_guest".into());
        }
        self.guest_light
    }
    async fn light_state(&mut self, _: Datum, state: u16) {
        self.log.push(format!("light_state({state})"));
    }
    async fn camo_set(&mut self, _: Datum, on: bool) {
        self.log.push(format!("camo_set({on})"));
    }
    async fn dialogue_voice(&mut self, _: Datum, speaker: Datum, at: usize) {
        self.log.push(format!("voice({:x},{at:x})", speaker.raw()));
    }
    async fn dialogue_start(&mut self, _: Datum, flags: u32, speaker: Datum, _at: usize) -> u32 {
        self.log.push(format!("start({flags:x},{:x},{_at:x})", speaker.raw()));
        0x55
    }
    async fn dialogue_sound_begin(&mut self, _: Datum, sound: u32, line: u16, at: usize) {
        self.log.push(format!("begin({sound:x},{line},{at:x})"));
    }
    async fn dialogue_sound_step(&mut self, _: Datum, sound: u32, line: u16, at: usize) {
        self.log.push(format!("step({sound:x},{line},{at:x})"));
    }
    async fn dialogue_sound_end(&mut self, _: Datum, sound: u32) {
        self.log.push(format!("end({sound:x})"));
    }
    async fn control_begin(&mut self, _: Datum) {
        self.log.push("control_begin".into());
    }
    async fn state_set(&mut self, _: Datum, n: u32) {
        self.log.push(format!("state_set({n:x})"));
    }
    async fn control_frame(&mut self, _: Datum) -> Option<ControlFrame> {
        self.log.push("control_frame".into());
        self.frame
    }
    async fn view_test(&mut self, _: Datum) -> bool {
        self.log.push("view".into());
        self.view
    }
    fn aim_rates(&self, _: Datum) -> [f32; 5] {
        self.rates
    }
    fn vector_88(&self) -> [f32; 3] {
        [0.0, 0.0, 0.0]
    }
    fn clamp_threshold(&self) -> f32 {
        0.0
    }
    fn byte_scale(&self) -> f32 {
        255.0
    }
    fn pi(&self) -> f32 {
        std::f32::consts::PI
    }
    fn turn_factor(&self) -> f32 {
        4.0
    }
    fn vector_b0(&self) -> [f32; 3] {
        [0.0, 0.0, 1.0]
    }
    fn aim_constants(&self) -> super::AimConstants {
        super::AimConstants {
            tau: std::f32::consts::TAU,
            wrap_span: 0.0,
            one: 1.0,
            neg_one: -1.0,
            small: 1.0e-4,
            hi: std::f32::consts::PI,
            lo: -std::f32::consts::PI,
            half: 0.5,
            two: 2.0,
            c10: 4.0,
            tiny: 1.0e-4,
        }
    }
    async fn wake_for_post(&mut self, _: Datum) {
        self.log.push("wake".into());
    }
}

impl Host {
    /// A live object of type `kind` with a body long enough for a unit and
    /// every link none.
    fn add(&mut self, kind: u8) -> Datum {
        let mut rec = ObjectRecord::with_core(0, kind, 0x500);
        rec.set_field(ObjectCore::BODY_KIND, kind);
        rec.set_unit_field(UnitPart::ACTOR, Datum::NONE);
        rec.set_unit_field(UnitPart::PLAYER, Datum::NONE);
        rec.set_unit_field(UnitPart::TEAM, -1);
        rec.set_unit_field(UnitPart::SEAT, -1);
        rec.set_unit_field(UnitPart::WEAPON_INDEX, -1);
        rec.set_unit_field(UnitPart::LEFT_WEAPON_INDEX, -1);
        rec.set_unit_field(UnitPart::WEAPONS, [Datum::NONE; 4]);
        rec.set_unit_field(UnitPart::DRIVER, Datum::NONE);
        rec.set_unit_field(UnitPart::GUNNER, Datum::NONE);
        rec.set_unit_field(UnitPart::INJURY_SOURCE, Datum::NONE);
        // The animation block starts in zeroed bytes.
        rec.set_field(ObjectCore::ANIMATION_MANAGER, 0x380);
        // The limits record includes a byte at +0x89. Point the word at +33e at
        // zeroed bytes (no clamp armed), where the definition's -1 would arm all.
        rec.set_unit_field(UnitPart::CHANNELS_OFFSET, 0x3c0);
        rec.set_field(ObjectCore::ENTITY, u32::MAX);
        Datum(self.table.alloc(rec).expect("a free slot").raw())
    }

    fn rec(&mut self, d: Datum) -> &mut ObjectRecord {
        rec_mut(&mut self.table, "test", d.raw())
    }
}

#[test]
fn timers_count_down_and_call_what_runs_out() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TIMED_TICKS, 1);
    r.set_unit_field(UnitPart::TIMED_VALUE, 5);
    r.set_unit_field(UnitPart::INJURY_TICKS, 1);
    r.set_unit_field(UnitPart::INJURY_WORD, 7);
    r.set_unit_field(UnitPart::INJURY_AMOUNT, 0x1234);
    r.set_unit_field(UnitPart::INJURY_SOURCE, Datum(9));
    r.set_unit_field(UnitPart::DELAY_TICKS, 1);
    assert!(block_on(timers(&mut h, u)));
    assert_eq!(h.log, ["injury(7,1234,9)"]);
    // The delay ran in the record: the flags lost, the unit awake, bit 5 set.
    assert_eq!(h.rec(u).body_u8(0x10a) & 0x20, 0x20);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::TIMED_TICKS), 0);
    assert_eq!(r.unit_field(UnitPart::TIMED_VALUE), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_TICKS), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_WORD), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_AMOUNT), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_SOURCE), Datum::NONE);
    assert_eq!(r.unit_field(UnitPart::DELAY_TICKS), 0);
}

#[test]
fn timers_leave_a_counter_at_or_under_zero_alone() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TIMED_TICKS, -3);
    r.set_unit_field(UnitPart::INJURY_TICKS, 0);
    assert!(!block_on(timers(&mut h, u)));
    assert!(h.log.is_empty());
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMED_TICKS), -3);
    // A counter with ticks left runs and calls nothing.
    let r = h.rec(u);
    r.set_unit_field(UnitPart::INJURY_TICKS, 2);
    r.set_unit_field(UnitPart::DELAY_TICKS, 2);
    assert!(block_on(timers(&mut h, u)));
    assert!(h.log.is_empty());
    assert_eq!(h.rec(u).unit_field(UnitPart::INJURY_TICKS), 1);
    assert_eq!(h.rec(u).unit_field(UnitPart::DELAY_TICKS), 1);
}

#[test]
fn camo_cloaks_an_unfriendly_actor_and_moves_the_level_and_blend() {
    let mut h = Host { dt: 0.5, blend_rate: 1.0, assassins: true, ..Default::default() };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::ACTOR, Datum(7));
    r.set_unit_field(UnitPart::TEAM, 3);
    r.set_unit_field(UnitPart::CAMO_RATE, 0.5);
    r.set_unit_field(UnitPart::CAMO_BLEND, 0.75);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["friendly(3)"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::FLAGS), 8);
    assert_eq!(r.unit_field(UnitPart::CAMO_LEVEL), 0.25);
    assert_eq!(r.unit_field(UnitPart::CAMO_BLEND), 0.25);
}

#[test]
fn camo_clamps_at_one_and_tells_the_entity_and_a_friend_stays_visible() {
    let mut h = Host { dt: 1.0, blend_rate: 1.0, assassins: true, friendly: true, ..Default::default() };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::FLAGS, 8 | 16);
    r.set_unit_field(UnitPart::CAMO_RATE, 0.5);
    r.set_unit_field(UnitPart::CAMO_LEVEL, 0.75);
    r.set_unit_field(UnitPart::CAMO_BLEND, 0.5);
    r.set_field(ObjectCore::ENTITY, 5);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["event(5,800000)"], "no actor: no gate, the entity is told");
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::CAMO_LEVEL), 1.0);
    assert_eq!(r.unit_field(UnitPart::CAMO_BLEND), 1.0);
    // An actor on a team the player's is friendly to is not cloaked.
    h.log.clear();
    let r = h.rec(u);
    r.set_unit_field(UnitPart::FLAGS, 0);
    r.set_unit_field(UnitPart::CAMO_LEVEL, 0.25);
    r.set_unit_field(UnitPart::ACTOR, Datum(7));
    r.set_unit_field(UnitPart::TEAM, 1);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["friendly(1)", "event(5,800000)"], "falling to 0 tells the entity as well");
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 0);
    assert_eq!(h.rec(u).unit_field(UnitPart::CAMO_LEVEL), 0.0);
    // A team out of range is not asked.
    h.log.clear();
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TEAM, 16);
    block_on(camo(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & 8, 8);
    assert!(!h.log.contains(&"friendly(16)".to_string()));
}

#[test]
fn idle_asks_the_states_then_the_weapons_and_stops_at_the_first_yes() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    h.rec(u).set_unit_field(UnitPart::WEAPON_INDEX, 1);
    h.rec(u).set_unit_field(UnitPart::WEAPONS, [Datum::NONE, Datum(0x42), Datum::NONE, Datum::NONE]);
    assert!(block_on(idle(&mut h, u)));
    assert_eq!(h.log, ["weapon(42)"], "no state is set: the weapons are asked");
    h.log.clear();
    // State 0 is bit 0 of the record's first state word.
    h.rec(u).body[0x304] |= 1;
    assert!(!block_on(idle(&mut h, u)));
    assert!(h.log.is_empty(), "a state set stops the weapons");
    h.rec(u).body[0x304] = 0;
    h.weapon_yes = true;
    assert!(!block_on(idle(&mut h, u)));
    assert_eq!(h.log.last().unwrap(), "weapon(42)");
}

#[test]
fn idle_is_no_for_a_parent_or_a_record_word_bit_and_asks_nothing() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    h.rec(u).body[0x304..0x308].copy_from_slice(&(1u32 << 27).to_le_bytes());
    assert!(!block_on(idle(&mut h, u)));
    h.rec(u).body[0x304..0x308].copy_from_slice(&0u32.to_le_bytes());
    h.rec(u).set_field(ObjectCore::PARENT, Datum(0x8001_0003));
    assert!(!block_on(idle(&mut h, u)));
    assert!(h.log.is_empty());
}

#[test]
#[should_panic(expected = "unit_update::idle: the record word at body+0x504 is outside the 0x500-byte body")]
fn idle_names_a_record_word_outside_the_body() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x500);
    block_on(idle(&mut h, u));
}

/// A vehicle with two seated bipeds: seat 0 (marked) on team `a`, seat 1 on
/// team `b`.
fn seated(h: &mut Host, a: i16, b: i16) -> (Datum, [Datum; 2]) {
    let v = h.add(1);
    let (u0, u1) = (h.add(0), h.add(0));
    for (u, seat, team) in [(u0, 0, a), (u1, 1, b)] {
        let r = h.rec(u);
        r.set_unit_field(UnitPart::SEAT, seat);
        r.set_unit_field(UnitPart::TEAM, team);
        r.set_field(ObjectCore::PARENT, v);
    }
    h.rec(v).set_field(ObjectCore::FIRST_CHILD, u0);
    h.rec(u0).set_field(ObjectCore::NEXT_SIBLING, u1);
    h.primary = vec![0];
    (v, [u0, u1])
}

#[test]
fn the_seat_walk_finds_the_seated_units_in_sibling_order() {
    let mut h = Host::default();
    let (v, [u0, u1]) = seated(&mut h, 2, 2);
    let mut walk = SeatWalk::begin(h.table(), u1.raw());
    // A unit not carried by its parent is its own top.
    assert_eq!((walk.root, walk.cur), (u1.raw(), u1.raw()));
    assert!(!walk.next(h.table()));
    let mut walk = SeatWalk::begin(h.table(), v.raw());
    assert!(walk.next(h.table()));
    assert_eq!((walk.found, walk.seat, walk.parent), (u0.raw(), 0, v.raw()));
    assert!(walk.next(h.table()));
    assert_eq!((walk.found, walk.seat), (u1.raw(), 1));
    assert!(!walk.next(h.table()));
}

#[test]
fn a_vehicles_team_is_what_its_seated_units_agree_on() {
    let mut h = Host::default();
    let (v, _) = seated(&mut h, 2, 2);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), 2);
    let (v, _) = seated(&mut h, 3, 2);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), -1, "the two disagree");
    // Only the unmarked seat is taken: its team stands.
    let (v, [u0, _]) = seated(&mut h, 3, 2);
    h.rec(u0).set_unit_field(UnitPart::SEAT, -1);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), 2);
    // Nobody is seated.
    let v = h.add(1);
    h.rec(v).set_unit_field(UnitPart::TEAM, 5);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), -1);
}

#[test]
fn a_units_team_is_its_players_or_its_actors_and_damage_bit_2_holds_it() {
    let mut h = Host { player_team: 4, actor_team: 6, ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::ACTOR, Datum(1));
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 6);
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(2));
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 4);
    h.player_team = 9;
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 4);
}

#[test]
fn the_update_calls_every_callee_in_order_and_ors_the_first_five() {
    let mut h = Host::default();
    let u = h.add(0);
    // The control update zeroes the desired aim, so the movement turns this aim back to it.
    h.rec(u).set_unit_field(UnitPart::AIM, [0.0, 1.0, 0.0]);
    assert!(block_on(update(&mut h, u)));
    let at = |h: &Host, what: &str| h.log.iter().position(|l| l == what).unwrap_or_else(|| panic!("{what} not called"));
    assert_eq!(h.log[0], "control_read");
    assert!(at(&h, "wake") < at(&h, "control_begin"));
    assert_eq!(h.log.last().unwrap(), "control_frame");
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DELAY_TICKS, 1);
    assert!(block_on(update(&mut h, u)), "a delayed effect counts");
    assert_eq!(h.rec(u).body_u8(0x10a) & 0x20, 0x20, "the delay ran");
}

/// A campaign player's unit: the player's datum set, the flashlight idle.
fn player_unit(h: &mut Host) -> Datum {
    h.campaign = true;
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(3));
    u
}

#[test]
fn the_light_ignores_a_unit_without_a_player() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::LIGHT_LEVEL, 0.5);
    block_on(light(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::LIGHT_LEVEL), 0.5);
    assert!(h.log.is_empty());
}

/// Multiplayer: a player's unit has the flashlight (retail's gate on the
/// campaign is lifted), and the camouflage toggle stays the campaign's.
#[test]
fn a_multiplayer_player_has_the_flashlight() {
    let mut h = Host { dt: 0.5, ..Default::default() };
    let u = h.add(0);
    h.campaign = false;
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(3));
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["light_state(5)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 29), 1 << 29);
    assert_eq!(h.rec(u).unit_field(UnitPart::LIGHT_LEVEL), 0.125);

    // The player's flag and the Envy skull are campaign rules: out of the
    // campaign they leave the flashlight, not the camouflage toggle.
    let mut h = Host { dt: 0.5, player_flag: true, envy: true, ..Default::default() };
    let u = h.add(0);
    h.campaign = false;
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(3));
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["light_state(5)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 15), 0, "no camouflage flip");
}

/// A feature that hooks `c50a0` keeps the guest body (Halo 1's scope and
/// flashlight hooks do, on every map). Retail's body returns at once outside
/// the campaign, so the kernel must still run there: the flashlight of a
/// multiplayer or sandbox player works with the hook installed. In the
/// campaign the guest body replaces the kernel.
#[test]
fn a_kept_guest_light_body_leaves_the_multiplayer_flashlight() {
    let mut h = Host { dt: 0.5, guest_light: true, ..Default::default() };
    let u = h.add(0);
    h.campaign = false;
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(3));
    // The test host supplies the control state before update. Preserve it
    // through the control step in both modes.
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    block_on(update(&mut h, u));
    assert!(h.log.contains(&"light_guest".to_string()), "the hook chain still runs");
    assert!(h.log.contains(&"light_state(5)".to_string()), "{:?}", h.log);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 29), 1 << 29);

    let mut h = Host { dt: 0.5, guest_light: true, ..Default::default() };
    let u = player_unit(&mut h);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    block_on(update(&mut h, u));
    assert!(h.log.contains(&"light_guest".to_string()));
    assert!(!h.log.iter().any(|l| l.starts_with("light_state")), "the guest body does the campaign's: {:?}", h.log);
}

#[test]
fn a_toggle_switches_the_light_and_the_level_follows() {
    let mut h = Host { dt: 0.5, ..Default::default() };
    let u = player_unit(&mut h);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["light_state(5)"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::FLAGS) & (1 << 29), 1 << 29);
    // The timer is 5 less one tick of 0.5; the level rises by 1 / round(30 * 0.25) = 1/8.
    assert_eq!(r.unit_field(UnitPart::LIGHT_TIMER), 4.5);
    assert_eq!(r.unit_field(UnitPart::LIGHT_LEVEL), 0.125);
    // Off again: the flag clears and the level falls by 1 / round(30 * 0.5) = 1/15.
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["light_state(5)", "light_state(4)"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::FLAGS) & (1 << 29), 0);
    assert_eq!(r.unit_field(UnitPart::LIGHT_LEVEL), 0.125 - 1.0 / 15.0);
}

#[test]
fn the_light_goes_out_with_its_timer_unless_the_game_is_paused() {
    let mut h = Host { dt: 1.0, ..Default::default() };
    let u = player_unit(&mut h);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::FLAGS, 1 << 29);
    r.set_unit_field(UnitPart::LIGHT_TIMER, 0.5);
    r.set_unit_field(UnitPart::LIGHT_LEVEL, 1.0);
    h.paused = true;
    block_on(light(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::LIGHT_TIMER), 0.0, "kept at 0");
    assert_ne!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 29), 0, "paused: stays on");
    h.paused = false;
    block_on(light(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 29), 0);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 1 << 29);
    h.rec(u).set_unit_field(UnitPart::LIGHT_TIMER, 3.0);
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    block_on(light(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 29), 0, "a cut light clears");
}

#[test]
fn the_player_flag_swaps_the_light_for_the_camouflage_toggle() {
    let mut h = Host { player_flag: true, ..Default::default() };
    let u = player_unit(&mut h);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 4);
    h.rec(u).set_unit_field(UnitPart::CAMO_TICKS, 2);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["camo_set(true)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 15), 1 << 15);
    assert_eq!(h.rec(u).unit_field(UnitPart::CAMO_TICKS), 1);
    // Mode 1 is already on: no call; the ticks run out into the off call.
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::CAMO_MODE, 1);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["camo_set(false)"]);
    // Mode 2 ends through the state call and clears.
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    h.rec(u).set_unit_field(UnitPart::CAMO_MODE, 2);
    h.rec(u).set_unit_field(UnitPart::CAMO_TICKS, 1);
    block_on(light(&mut h, u));
    assert_eq!(h.log, ["light_state(3)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::CAMO_MODE), 0);
}

/// A unit whose dialogue block is at body `0x348`, after the unit part.
fn talker(h: &mut Host) -> (Datum, usize) {
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DIALOGUE_OFFSET, 0x348);
    (u, 0x348)
}

fn put16(h: &mut Host, u: Datum, at: usize, v: u16) {
    h.rec(u).body[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(h: &mut Host, u: Datum, at: usize, v: u32) {
    h.rec(u).body[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn a_line_starts_steps_and_ends_in_order() {
    let mut h = Host::default();
    let (u, b) = talker(&mut h);
    put16(&mut h, u, b + 0x0c, 1);
    put16(&mut h, u, b + 0x0e, 9);
    put32(&mut h, u, b + 0x08, 0xf1a9);
    put32(&mut h, u, b + 0x10, 0x4001);
    put32(&mut h, u, b + 0x1c, u32::MAX);
    block_on(dialogue(&mut h, u));
    // The sound is begun by the host from the block's `+0x1c`: the test's
    // host does not set it, so the sound stays none and `20fd50` is not
    // called.
    assert_eq!(h.log, ["voice(4001,360)", "start(f1a9,4001,360)", "begin(ffffffff,9,368)", "step(ffffffff,9,368)"]);
    assert_eq!(h.rec(u).body[b + 0x48], 1);
    assert_eq!(h.rec(u).body[b + 0x49], 1);
    assert_eq!(h.rec(u).body[b + 0x4a], 1, "the lead flag");
    assert_eq!(u16::from_le_bytes(h.rec(u).body[b + 0x0c..b + 0x0e].try_into().unwrap()), 0, "the line is over");
    assert_eq!(u32::from_le_bytes(h.rec(u).body[b + 0x54..b + 0x58].try_into().unwrap()), 0x55);
}

#[test]
fn a_line_with_a_running_timer_waits_and_a_sound_is_ended() {
    let mut h = Host::default();
    let (u, b) = talker(&mut h);
    put16(&mut h, u, b + 0x0c, 1);
    put16(&mut h, u, b + 0x4c, 2);
    h.rec(u).body[b + 0x48] = 1;
    put32(&mut h, u, b + 0x1c, 0x66);
    block_on(dialogue(&mut h, u));
    assert_eq!(h.log, ["step(66,0,368)"], "the sound steps once; the +4c timer holds the line");
    block_on(dialogue(&mut h, u));
    assert_eq!(u32::from_le_bytes(h.rec(u).body[b + 0x54..b + 0x58].try_into().unwrap()), u32::MAX);
    assert_eq!(h.log, ["step(66,0,368)", "end(66)"]);
}

#[test]
fn an_idle_dialogue_only_counts_down_and_drifts() {
    let mut h = Host::default();
    let (u, b) = talker(&mut h);
    put16(&mut h, u, b + 0x3c, 1);
    put16(&mut h, u, b + 0x3e, 3);
    put16(&mut h, u, b + 0x40, 5);
    put16(&mut h, u, b + 0x42, 0);
    h.rec(u).set_unit_field(UnitPart::DIALOGUE_DECAY, 2.0);
    block_on(dialogue(&mut h, u));
    let w = |h: &mut Host, o: usize| u16::from_le_bytes(h.rec(u).body[b + o..b + o + 2].try_into().unwrap());
    assert_eq!(w(&mut h, 0x3e), 2);
    assert_eq!(w(&mut h, 0x3c), 3, "refilled from 30 * 0.1");
    assert_eq!(w(&mut h, 0x40), 4);
    assert_eq!(w(&mut h, 0x42), 0);
    // The step is -2 clamped to the low bound -0.5.
    assert_eq!(h.rec(u).unit_field(UnitPart::DIALOGUE_DECAY), 1.5);
    assert!(h.log.is_empty());
}

#[test]
#[should_panic(expected = "unit_update::dialogue: the block at body+0x4f0")]
fn a_block_outside_the_body_is_a_named_panic() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DIALOGUE_OFFSET, 0x4f0);
    block_on(dialogue(&mut h, u));
}

#[test]
fn an_unpowered_definition_does_nothing() {
    let mut h = Host { unpowered: true, ..Default::default() };
    let u = h.add(0);
    assert!(!block_on(seats(&mut h, u)));
    assert!(h.log.is_empty());
}

#[test]
fn a_powered_seat_moves_toward_one_when_occupied_and_toward_zero_when_not() {
    let mut h = Host { seat_seconds: vec![2.0, 0.0], ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DRIVER, Datum(5));
    h.rec(u).set_unit_field(UnitPart::GUNNER, Datum(5));
    h.rec(u).set_unit_field(UnitPart::SEAT_POWER, [0.5, 0.25]);
    assert!(block_on(seats(&mut h, u)));
    // Seat 0: 1 / (30 * 2) up; seat 1: the gunner is the driver, so it is
    // empty, and its time is not above 0: straight to 0.
    assert_eq!(h.rec(u).unit_field(UnitPart::SEAT_POWER), [1.0 / 60.0 + 0.5, 0.0]);
    // A seat at its end does not move: the answer is false.
    h.rec(u).set_unit_field(UnitPart::SEAT_POWER, [1.0, 0.0]);
    assert!(!block_on(seats(&mut h, u)));
    // The unit's death sends an occupied seat down.
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    assert!(block_on(seats(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::SEAT_POWER), [1.0 - 1.0 / 60.0, 0.0]);
}

#[test]
fn the_self_driven_flag_occupies_the_first_seat_and_a_gunner_the_second() {
    let mut h = Host { seat_seconds: vec![1.0, 1.0], ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    h.rec(u).set_unit_field(UnitPart::GUNNER, Datum(9));
    assert!(block_on(seats(&mut h, u)));
    let p = h.rec(u).unit_field(UnitPart::SEAT_POWER);
    assert_eq!(p, [1.0 / 30.0, 1.0 / 30.0]);
}

#[test]
#[should_panic(expected = "unit_update::seats: the definition")]
fn a_third_powered_seat_is_a_named_panic() {
    let mut h = Host { seat_seconds: vec![1.0; 3], ..Default::default() };
    let u = h.add(0);
    block_on(seats(&mut h, u));
}

#[test]
fn a_lost_control_clears_its_flag_and_sets_the_state() {
    let f = ControlFrame { position: [1.0, 1.0, 1.0], limits: [0.0, 1.0], ..frame() };
    let mut h = Host { frame: Some(f), ..Default::default() };
    let v = h.add(1);
    let u = h.add(0);
    h.rec(u).set_field(ObjectCore::PARENT, v);
    h.rec(u).set_unit_field(UnitPart::SEAT, 0);
    block_on(seats(&mut h, u));
    assert_eq!(h.log, ["control_begin", "control_frame", "state_set(1e)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 26), 0);
    // At the game's end phase the flag stays and nothing is called.
    h.log.clear();
    h.phase = 4;
    h.rec(u).set_unit_field(UnitPart::CONTROL_POSITION, [0.0; 3]);
    h.rec(u).set_unit_field(UnitPart::CONTROL_VELOCITY, [0.0; 3]);
    block_on(seats(&mut h, u));
    assert_eq!(h.log, ["control_begin", "control_frame"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & (1 << 26), 1 << 26);
}

fn frame() -> ControlFrame {
    ControlFrame {
        scale: 1.0,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        position: [0.0, 0.0, 0.0],
        gains: [2.0, 3.0, 4.0],
        limits: [0.0, 0.0],
    }
}

#[test]
fn the_refresh_without_a_frame_zeroes_the_response_and_blends() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::CONTROL_RESPONSE, [1.0, 2.0, 3.0]);
    h.rec(u).set_unit_field(UnitPart::CONTROL_BLEND, [4.0, 8.0, 12.0]);
    h.rec(u).set_unit_field(UnitPart::FLAGS, (1 << 25) | (1 << 26));
    block_on(refresh(&mut h, u));
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::FLAGS), 0);
    assert_eq!(r.unit_field(UnitPart::CONTROL_RESPONSE), [0.0; 3]);
    assert_eq!(r.unit_field(UnitPart::CONTROL_BLEND), [3.0, 6.0, 9.0]);
}

#[test]
fn a_reset_blend_uses_the_second_weights_once() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 1 << 28);
    h.rec(u).set_unit_field(UnitPart::CONTROL_BLEND, [4.0, 4.0, 4.0]);
    block_on(refresh(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 0);
    assert_eq!(h.rec(u).unit_field(UnitPart::CONTROL_BLEND), [2.0; 3]);
}

#[test]
fn the_response_is_the_acceleration_along_the_axes_scaled_and_checked() {
    let mut h = Host { frame: Some(ControlFrame { position: [1.0, 2.0, 3.0], limits: [10.0, 100.0], ..frame() }), ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::CONTROL_POSITION, [0.0, 1.0, 2.0]);
    block_on(refresh(&mut h, u));
    // Velocity (1,1,1)*30; acceleration (30,30,30)*30 = 900; forward x,
    // the cross of forward and up (here +y), up z, each by its gain.
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::CONTROL_VELOCITY), [30.0; 3]);
    assert_eq!(r.unit_field(UnitPart::CONTROL_POSITION), [1.0, 2.0, 3.0]);
    assert_eq!(r.unit_field(UnitPart::CONTROL_RESPONSE), [900.0 * 2.0, 900.0 * 3.0, 900.0 * 4.0]);
    // Over the first limit: flag 25. The second limit needs a seat.
    assert_eq!(r.unit_field(UnitPart::FLAGS), 1 << 25);
}

#[test]
fn the_second_limit_needs_a_seat_and_the_view_test_in_mode_two() {
    let f = ControlFrame { position: [1.0, 1.0, 1.0], limits: [0.0, 1.0], ..frame() };
    let mut h = Host { frame: Some(f), mode: 2, ..Default::default() };
    let v = h.add(1);
    let u = h.add(0);
    h.rec(u).set_field(ObjectCore::PARENT, v);
    h.rec(u).set_unit_field(UnitPart::SEAT, 1);
    h.view = true;
    block_on(refresh(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 0, "the view test answered yes");
    assert_eq!(h.log, ["control_frame", "view"]);
    h.view = false;
    block_on(refresh(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 1 << 26);
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::SEAT, -1);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 0);
    h.rec(u).set_unit_field(UnitPart::CONTROL_POSITION, [0.0; 3]);
    h.rec(u).set_unit_field(UnitPart::CONTROL_VELOCITY, [0.0; 3]);
    block_on(refresh(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 0, "no seat, no flag");
    assert_eq!(h.log, ["control_frame"]);
}

#[test]
fn a_dead_unit_with_a_body_kind_or_a_failed_test_has_no_response() {
    let mut h = Host { frame: Some(ControlFrame { position: [1.0, 0.0, 0.0], ..frame() }), ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    h.rec(u).set_unit_field(UnitPart::CONTROL_RESPONSE, [7.0; 3]);
    block_on(refresh(&mut h, u));
    assert_eq!(h.log, ["control_frame"], "the landing test answered no: skipped");
    assert_eq!(h.rec(u).unit_field(UnitPart::CONTROL_RESPONSE), [0.0; 3]);
    // The landing test passes: the biped may land, has been up the 15 ticks
    // (30 a second, half a second) and is in state 3.
    let r = h.rec(u);
    r.set_part_field(BipedPart::FLAGS, 1);
    r.set_part_field(BipedPart::AIRBORNE_TICKS, 15);
    r.set_part_field(BipedPart::STATE, 3);
    h.log.clear();
    block_on(refresh(&mut h, u));
    assert_eq!(h.log, ["control_frame"]);
    assert_ne!(h.rec(u).unit_field(UnitPart::CONTROL_RESPONSE), [0.0; 3]);
}

/// A unit whose weapon states stay as they are (the damage gate), so a
/// test of the timers sees only them.
fn kept_unit(h: &mut Host) -> Datum {
    let u = h.add(0);
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    u
}

#[test]
fn state_counts_its_timers_and_sets_two_states_when_the_first_runs_out() {
    let mut h = Host::default();
    let u = kept_unit(&mut h);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TIMER_A, 1);
    r.set_unit_field(UnitPart::TIMER_B, 2);
    assert!(block_on(state(&mut h, u)));
    assert_eq!(h.log, ["state_set(13)", "state_set(9)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMER_A), 0);
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMER_B), 1);
    h.log.clear();
    assert!(block_on(state(&mut h, u)), "a running timer counts");
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMER_B), 0);
    assert!(!block_on(state(&mut h, u)), "nothing left to count");
}

#[test]
fn state_runs_the_gate_the_flags_pick() {
    let mut h = Host::default();
    let u = kept_unit(&mut h);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    // The channels block's gate bytes: present, with neither flag.
    h.rec(u).set_unit_field(UnitPart::CHANNELS_OFFSET, 0x300);
    h.rec(u).body[0x389] = 1;
    assert!(block_on(state(&mut h, u)));
    assert_eq!(h.log, ["113d20"], "the clear gate is not clear: step");
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 1 << 27);
    h.rec(u).body[0x38b] = 3;
    assert!(!block_on(state(&mut h, u)), "the set gate is set: no step");
    assert!(h.log.is_empty());
}

#[test]
fn state_tells_each_held_weapon_its_flags() {
    let mut h = Host { ready: true, ..Default::default() };
    let u = kept_unit(&mut h);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::WEAPON_INDEX, 1);
    r.set_unit_field(UnitPart::WEAPONS, [Datum::NONE, Datum(0x42), Datum::NONE, Datum::NONE]);
    r.set_unit_field(UnitPart::CONTROL_FLAGS, (1 << 17) | (1 << 29));
    r.set_unit_field(UnitPart::WEAPON_VALUE, [2.5, 0.0]);
    r.set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    block_on(state(&mut h, u));
    // Bit 17 is the second flag, bit 29 the ninth, the weapon is ready
    // (0x20) and the pose is not none (0x40).
    assert_eq!(h.log, ["ready", "weapon_flags(42,164,2.5)"]);
    // A count above 0 holds the weapon back, but the record word's bit 8
    // (the first hand) readies it again.
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::WEAPON_COUNT, 1);
    h.ready = false;
    h.rec(u).body[0x304..0x308].copy_from_slice(&0x100u32.to_le_bytes());
    block_on(state(&mut h, u));
    assert_eq!(h.log, ["ready", "weapon_flags(42,164,2.5)"]);
}

#[test]
fn state_scales_zoom_in_and_resets_the_phase_on_zoom_out() {
    let mut h = Host {
        def_flags: 1 << 11,
        zoom_levels: 5,
        zoom_in: 0x11,
        zoom_out: 0x22,
        ..Default::default()
    };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::HELD_LAST, [-1, -1]);
    r.set_unit_field(UnitPart::ZOOM_LEVEL, -1);
    r.set_unit_field(UnitPart::ZOOM_LEVEL_WANT, 3);
    r.set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    r.set_unit_field(UnitPart::ZOOM_PHASE, 7.0);
    assert!(!block_on(state(&mut h, u)));
    assert_eq!(h.log, ["zoom(11,0.75)"]);
    assert_eq!(h.rec(u).unit_field(UnitPart::ZOOM_LEVEL), 3);
    // The failed idle test forces zoom out and clears the phase.
    h.log.clear();
    h.rec(u).body[0x304] |= 1;
    block_on(state(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::ZOOM_LEVEL), -1);
    assert_eq!(h.rec(u).unit_field(UnitPart::ZOOM_PHASE), 0.0);
    assert_eq!(h.log.last().unwrap(), "zoom(22,1)");
}

#[test]
fn state_stamps_the_held_slot_and_sets_the_state_of_a_changed_hand() {
    let mut h = Host { time: 99, ..Default::default() };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::WEAPON_INDEX, 2);
    r.set_unit_field(UnitPart::HELD_LAST, [2, 0]);
    r.set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    block_on(state(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::WEAPON_STAMPS), [0, 0, 99, 0]);
    // The left hand has no weapon (-1) against slot 0 last time: state 0x12.
    assert_eq!(h.log.iter().filter(|l| l.starts_with("state_set")).collect::<Vec<_>>(), ["state_set(12)"]);
}

/// A grenade step that picks slot 3 for any unit, as a game with four
/// slots would for one that holds only a firebomb (Halo 2's walk never
/// leaves slots 0 and 1, so the unit wants slot 1).
struct Fourth;

impl crate::grenade_steps::GrenadeStep for Fourth {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo3
    }
    fn pick(
        &self,
        _: u32,
        want: i16,
        third: i16,
        held: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<u16, crate::grenade_steps::Unported> {
        assert_eq!((want, third, held.selected, held.low), (1, 0, -1, [0, 0]), "what the unit's bytes say");
        Ok(3)
    }
    fn pickup(
        &self,
        _: u32,
        _: u32,
        _: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<Option<crate::grenade_steps::Pickup>, crate::grenade_steps::Unported> {
        Err("unused")
    }
    fn start(
        &self,
        _: u32,
        _: crate::grenade_steps::ThrowCtx,
        _: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<Result<crate::grenade_steps::ThrowStart, crate::grenade_steps::Refused>, crate::grenade_steps::Unported>
    {
        Err("unused")
    }
    fn release(
        &self,
        _: u32,
        _: u8,
        _: crate::grenade_steps::ThrowCtx,
        _: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<Option<crate::grenade_steps::Release>, crate::grenade_steps::Unported> {
        Err("unused")
    }
    fn drops(
        &self,
        _: u32,
        _: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<(Vec<crate::grenade_steps::Dropped>, crate::grenade_steps::Slots), crate::grenade_steps::Unported> {
        Err("unused")
    }
    fn loadout(
        &self,
        _: u32,
        _: crate::grenade_steps::Loadout,
        _: crate::grenade_steps::Held,
        _: &mut dyn crate::grenade_steps::GrenadeStepHost,
    ) -> Result<crate::grenade_steps::Slots, crate::grenade_steps::Unported> {
        Err("unused")
    }
    fn forget(&self, _: u32, _: &mut dyn crate::grenade_steps::GrenadeStepHost) {}
}

/// A unit that wants slot 1 with nothing selected and no counts in the
/// body's two bytes, in a match with `format` globals under `model`.
fn wanting_the_fourth(
    format: sim_tags::formats::TagFormat,
    model: crate::movement::MovementModel,
) -> (Host, Datum) {
    let mut steps = crate::grenade_steps::GrenadeSteps::default();
    steps.register(std::sync::Arc::new(Fourth));
    let mut h = Host {
        grenade_steps: Some(std::sync::Arc::new(steps)),
        grenade_format: Some(format),
        grenade_model: Some(model),
        ..Default::default()
    };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    r.set_unit_field(UnitPart::GRENADE_WANT, 1);
    r.set_unit_field(UnitPart::GRENADE_INDEX, -1);
    (h, u)
}

#[test]
fn state_asks_a_registered_grenade_step_for_the_slot_in_a_match_it_serves() {
    use crate::movement::MovementModel;
    use sim_tags::formats::TagFormat;
    let (mut h, u) = wanting_the_fourth(TagFormat::Halo3, MovementModel::Halo3);
    block_on(state(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::GRENADE_INDEX), 3, "the step's slot, past Halo 2's two");
}

#[test]
fn state_keeps_halo_2_s_two_slots_unless_the_globals_and_the_model_are_the_step_s() {
    use crate::movement::MovementModel;
    use sim_tags::formats::TagFormat;
    for (format, model) in [
        (TagFormat::Halo2, MovementModel::Halo3),
        (TagFormat::Halo2, MovementModel::Halo2),
    ] {
        let (mut h, u) = wanting_the_fourth(format, model);
        block_on(state(&mut h, u));
        assert_eq!(
            h.rec(u).unit_field(UnitPart::GRENADE_INDEX),
            -1,
            "{format:?} globals under {model}: Halo 2's walk finds no count and takes none"
        );
    }
}

#[test]
#[should_panic(expected = "grenades: the match has another game's grenade table and its movement model does not enable it")]
fn another_game_s_grenade_table_under_a_model_that_does_not_enable_it_is_a_gap() {
    use crate::movement::MovementModel;
    use sim_tags::formats::TagFormat;
    let (mut h, u) = wanting_the_fourth(TagFormat::Halo3, MovementModel::Halo2);
    block_on(state(&mut h, u));
}

#[test]
fn control_takes_the_seat_facing_when_the_flag_says_so() {
    let mut h = Host { def_flags: 1 << 11, ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::FLAGS, 1 << 21);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0xff);
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.log, ["control_read", "seat_facing"]);
    let r = h.rec(u);
    for f in [UnitPart::DESIRED_FACING, UnitPart::DESIRED_AIM, UnitPart::DESIRED_LOOK] {
        assert_eq!(r.unit_field(f), [7.0, 8.0, 9.0]);
    }
    assert_eq!(r.unit_field(UnitPart::THROTTLE), [4.0, 5.0, 6.0]);
    assert_eq!(r.unit_field(UnitPart::CONTROL_FLAGS), 0);
}

#[test]
fn control_turns_the_forward_by_the_parents_node_or_keeps_it() {
    let mut h = Host { def_flags: 1 << 11, ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_field(ObjectCore::FORWARD, [1.0, 1.0, 1.0]);
    assert!(!block_on(control(&mut h, u)), "nothing changed to report");
    assert_eq!(h.rec(u).unit_field(UnitPart::DESIRED_AIM), [1.0, 1.0, 1.0]);
    assert_eq!(h.rec(u).unit_field(UnitPart::THROTTLE), [1.5, 2.5, 3.5]);
    // A parent: node 1's matrix at nodes_offset + 0x34.
    let p = h.add(1);
    h.rec(p).set_field(ObjectCore::NODES_OFFSET, 0x300);
    for (k, v) in [(4usize, 2.0f32), (0x14, 3.0), (0x24, 4.0)] {
        let at = 0x300 + 0x34 + k;
        h.rec(p).body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    h.rec(u).set_field(ObjectCore::PARENT, p);
    h.rec(u).set_field(ObjectCore::PARENT_NODE, 1);
    block_on(control(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::DESIRED_FACING), [2.0, 3.0, 4.0]);
    // The facing is kept when flag 1 says so, and the control flags with it.
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0x55);
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::CONTROL_FLAGS), 0x55);
}

#[test]
fn control_ors_the_timed_bits_and_toggles_on_the_count() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::WEAPON_COUNT, 3);
    r.set_unit_field(UnitPart::TIMED_BITS, 0x1_0001);
    assert!(block_on(control(&mut h, u)));
    let r = h.rec(u);
    // 3 % 30 is not 0: the toggle is cleared. The count falls.
    assert_eq!(r.unit_field(UnitPart::CONTROL_FLAGS), 1);
    assert_eq!(r.unit_field(UnitPart::WEAPON_VALUE)[0], 1.0);
    assert_eq!(r.unit_field(UnitPart::WEAPON_COUNT), 2);
    r.set_unit_field(UnitPart::WEAPON_COUNT, 30);
    r.set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    block_on(control(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::CONTROL_FLAGS), 0x1_0001);
    // The last tick clears the bits.
    let r = h.rec(u);
    r.set_unit_field(UnitPart::WEAPON_COUNT, 1);
    r.set_unit_field(UnitPart::TIMED_BITS, 4);
    block_on(control(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMED_BITS), 0);
}

#[test]
fn control_lends_the_drivers_control_and_the_gunners_aim() {
    let mut h = Host::default();
    let d = h.add(0);
    h.rec(d).set_unit_field(UnitPart::CONTROL_FLAGS, 0x3_0005);
    h.rec(d).set_unit_field(UnitPart::DESIRED_FACING, [9.0; 3]);
    h.rec(d).set_unit_field(UnitPart::THROTTLE, [5.0; 3]);
    let g = h.add(0);
    h.rec(g).set_unit_field(UnitPart::CONTROL_FLAGS, 0x1_0020);
    h.rec(g).set_unit_field(UnitPart::DESIRED_AIM, [6.0; 3]);
    h.rec(g).set_unit_field(UnitPart::WEAPON_VALUE, [0.5, 0.0]);
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DRIVER, d);
    h.time = 77;
    // The driver's name is not one of the two, and its test says no: lend.
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.log, ["control_read"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::CONTROL_FLAGS), 5, "the low half only");
    assert_eq!(r.unit_field(UnitPart::DESIRED_FACING), [9.0; 3]);
    assert_eq!(r.unit_field(UnitPart::THROTTLE), [5.0; 3]);
    // The gunner, its state neither 0 nor 2: aim, high flags, bit 5, value.
    h.log.clear();
    h.rec(u).set_unit_field(UnitPart::DRIVER, Datum::NONE);
    h.rec(u).set_unit_field(UnitPart::GUNNER, g);
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    // The gunner's overlay name is one of the image's five.
    let ab = usize::try_from(h.rec(g).field(ObjectCore::ANIMATION_MANAGER)).unwrap();
    h.rec(g).set_body_u32(ab + crate::anim_channels::block::NAME_B, 0x66);
    h.link_names = Some([1, 2, 0x66, 4, 5]);
    h.link_value = 1;
    assert!(block_on(control(&mut h, u)));
    // The unit's own stance names none of the two: `1143d0` passes at once.
    assert_eq!(h.log, ["control_read", "link_state"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::DESIRED_AIM), [6.0; 3]);
    assert_eq!(r.unit_field(UnitPart::DESIRED_LOOK), [6.0; 3]);
    assert_eq!(r.unit_field(UnitPart::CONTROL_FLAGS), 0x1_0020);
    assert_eq!(r.unit_field(UnitPart::WEAPON_VALUE)[0], 0.5);
    assert_eq!(r.unit_field(UnitPart::CONTROL_STAMP), 77, "a high control flag stamps the time");
    // A gunner state of 0 leaves the aim alone.
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    h.rec(u).set_unit_field(UnitPart::DESIRED_AIM, [1.0; 3]);
    h.link_value = 0;
    block_on(control(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::DESIRED_AIM), [1.0; 3]);
}

#[test]
fn control_ramps_by_the_definition() {
    let mut h = Host { def_flags: (1 << 11) | (1 << 28), dt: 0.25, ramp: [1.0, 1.0, 2.0, 3.0], ..Default::default() };
    let u = h.add(0);
    // The facing is kept, so the control flags stay as the test sets them.
    h.rec(u).set_unit_field(UnitPart::FLAGS, 2);
    // Nothing up and the level at 0: nothing moves.
    block_on(control(&mut h, u));
    assert_eq!((h.rec(u).unit_field(UnitPart::RAMP_A), h.rec(u).unit_field(UnitPart::RAMP_B)), (0.0, 0.0));
    // Falling: the hold is non-zero.
    h.rec(u).set_unit_field(UnitPart::RAMP_A, 1.0);
    h.rec(u).set_unit_field(UnitPart::RAMP_B, 1.0);
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_A), 0.75);
    h.rec(u).set_unit_field(UnitPart::RAMP_A, 0.2);
    block_on(control(&mut h, u));
    assert_eq!((h.rec(u).unit_field(UnitPart::RAMP_A), h.rec(u).unit_field(UnitPart::RAMP_B)), (0.0, 0.0));
    // Rising to the second part of the ramp.
    h.dt = 0.5;
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0x800);
    h.rec(u).set_unit_field(UnitPart::RAMP_A, 2.5);
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_A), 5.0, "the level 3.0 plus the ramp's 2.0");
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_B), 3.0);
    // The first part: the level has not passed the ramp's sum.
    h.rec(u).set_unit_field(UnitPart::RAMP_A, 0.0);
    h.rec(u).set_unit_field(UnitPart::RAMP_B, 0.0);
    assert!(block_on(control(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_A), 0.5);
    // Held down with a level in the middle: the ramp's blend.
    h.rec(u).set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    h.rec(u).set_unit_field(UnitPart::RAMP_A, 1.0);
    h.rec(u).set_unit_field(UnitPart::RAMP_B, 0.0);
    block_on(control(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_A), 4.25);
    assert_eq!(h.rec(u).unit_field(UnitPart::RAMP_B), 2.25);
}

#[test]
fn a_still_pair_copies_its_desired_direction_and_sets_the_velocity() {
    let mut h = Host { dt: 0.033, ..Default::default() };
    let u = h.add(0);
    // A player's unit with no parent: the clamp does not run (`c4970`).
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(1));
    h.rec(u).set_unit_field(UnitPart::DESIRED_AIM, [0.0, 1.0, 0.0]);
    h.rec(u).set_unit_field(UnitPart::DESIRED_LOOK, [0.0, 0.0, 1.0]);
    assert!(block_on(movement(&mut h, u)), "an aim that moved wakes the unit");
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::AIM), [0.0, 1.0, 0.0]);
    assert_eq!(r.unit_field(UnitPart::LOOK), [0.0, 0.0, 1.0]);
    // Both velocities are the constant vector, the fraction bytes zero.
    let word = |r: &ObjectRecord, at: usize| f32::from_le_bytes(r.body[at..at + 4].try_into().unwrap());
    assert_eq!([word(r, 0x174), word(r, 0x178), word(r, 0x17c)], [1.5, 2.5, 3.5]);
    assert_eq!([word(r, 0x198), word(r, 0x19c), word(r, 0x1a0)], [1.5, 2.5, 3.5]);
    assert_eq!((r.body[0x243], r.body[0x1f8]), (0, 0));
    assert!(h.log.contains(&"wake".to_string()));
    // Nothing left to move, nothing woken.
    h.log.clear();
    assert!(!block_on(movement(&mut h, u)));
    assert!(!h.log.contains(&"wake".to_string()));
}

#[test]
fn a_unit_the_definition_or_the_damage_stops_does_not_move() {
    let mut h = Host { def_flags: 1 << 10, ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DESIRED_AIM, [0.0, 1.0, 0.0]);
    assert!(!block_on(movement(&mut h, u)));
    assert_eq!(h.rec(u).unit_field(UnitPart::AIM), [0.0; 3]);
    h.def_flags = 0;
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    assert!(!block_on(movement(&mut h, u)));
    assert!(h.log.is_empty());
}

#[test]
fn a_moving_pair_turns_by_the_limits_records_bit_or_in_the_world() {
    let mut h = Host { dt: 0.033, rates: [2.0, 2.0, 0.0, 3.0, 3.0], ..Default::default() };
    let u = h.add(0);
    // The limits record at body 0x300: bit 5 arms the aim, bit 6 the look.
    h.rec(u).body[0x33e..0x340].copy_from_slice(&0x300i16.to_le_bytes());
    h.rec(u).body[0x300] = 1 << 5;
    block_on(movement(&mut h, u));
    // The aim's frame is the unit's, and the aim update is typed: no callout
    // of its own. The look is not armed and turns in the world.
    // The look is not armed and turns in the world (`11f0d0`, typed): no
    // callout of its own.
    assert!(!h.log.iter().any(|l| l.starts_with("turn")));
    assert!(!h.log.iter().any(|l| l.starts_with("aim_update")));
}

#[test]
fn the_clamp_pulls_a_direction_past_the_yaw_limit_back_to_it() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    // The frame (`b9fc0`, typed) is the unit's own: forward x, up z, so the
    // left is y and a direction along y is a yaw of a quarter turn.
    r.set_field(ObjectCore::PARENT, Datum::NONE);
    r.set_field(ObjectCore::FORWARD, [1.0, 0.0, 0.0]);
    r.set_field(ObjectCore::UP, [0.0, 0.0, 1.0]);
    r.body[0x33e..0x340].copy_from_slice(&0x300i16.to_le_bytes());
    r.body[0x300] = 1 << 5;
    for (k, v) in [-0.5f32, 0.5, -0.25, 0.25].iter().enumerate() {
        r.body[0x304 + 4 * k..0x308 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    let (clamped, d) = block_on(clamp(&mut h, u, [0.0, 1.0, 0.0], false));
    assert!(clamped);
    assert!((d[0] - 0.5f32.cos()).abs() < 1e-6 && (d[1] - 0.5f32.sin()).abs() < 1e-6 && d[2].abs() < 1e-6, "{d:?}");
    // Inside the limits it is left as it was; with the bit clear it never runs.
    let (clamped, d) = block_on(clamp(&mut h, u, [1.0, 0.1, 0.0], false));
    assert!(!clamped);
    assert_eq!(d, [1.0, 0.1, 0.0]);
    h.rec(u).body[0x300] = 0;
    assert!(!block_on(clamp(&mut h, u, [0.0, 1.0, 0.0], false)).0);
}

// The turret detach trigger (`detach`).

mod detach_tests {
    use std::sync::Arc;

    use sim_tags::formats::TagFormat;

    use super::*;
    use crate::detach_rules::{Ammo, Detach, DetachRule, DetachRules};
    use crate::movement::MovementModel;

    /// A Halo 3 rule that detaches the path `turret` into the
    /// weapon of the same path after three ticks.
    struct Fake;

    impl DetachRule for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn hold_ticks(&self) -> u16 {
            3
        }
        fn detach(&self, vehicle: &str, ammo: Ammo) -> Option<Detach> {
            (vehicle == "turret").then(|| Detach { weapon: vehicle.into(), ammo })
        }
    }

    fn rules() -> DetachRules {
        let mut r = DetachRules::default();
        r.register(Arc::new(Fake));
        r.insert(MovementModel::Halo2, crate::bridge::Entry::Off);
        r
    }

    /// A player's unit seated in a turret; the turret's handle too.
    fn seated(h: &mut Host) -> (Datum, Datum) {
        let turret = h.add(1);
        let unit = h.add(0);
        h.rec(unit).set_field(ObjectCore::PARENT, turret);
        h.rec(unit).set_unit_field(UnitPart::SEAT, 0);
        h.rec(unit).set_unit_field(UnitPart::PLAYER, Datum(3));
        press(h, unit, true);
        h.path = Some("turret".into());
        h.ammo = Ammo { loaded: 40, reserve: 120 };
        (unit, turret)
    }

    /// The player's input writing the action into the unit's control flags.
    fn press(h: &mut Host, unit: Datum, down: bool) {
        let flags = h.rec(unit).unit_field(UnitPart::CONTROL_FLAGS);
        let flags = if down { flags | detach::ACTION } else { flags & !detach::ACTION };
        h.rec(unit).set_unit_field(UnitPart::CONTROL_FLAGS, flags);
    }

    fn tick(h: &mut Host, unit: Datum, format: TagFormat) {
        block_on(detach::hold(h, unit, &rules(), move |_| MovementModel::of_format(format)));
    }

    #[test]
    fn the_action_held_for_the_rules_ticks_detaches_with_the_turrets_rounds() {
        let mut h = Host::default();
        let (unit, turret) = seated(&mut h);
        tick(&mut h, unit, TagFormat::Halo3);
        tick(&mut h, unit, TagFormat::Halo3);
        assert!(h.applied.is_empty(), "two ticks of three");
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.applied, [(unit, turret, Detach { weapon: "turret".into(), ammo: Ammo { loaded: 40, reserve: 120 } })]);
        // The count starts again: one more tick detaches nothing.
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.applied.len(), 1);
    }

    #[test]
    fn a_release_starts_the_count_again() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        tick(&mut h, unit, TagFormat::Halo3);
        tick(&mut h, unit, TagFormat::Halo3);
        press(&mut h, unit, false);
        tick(&mut h, unit, TagFormat::Halo3);
        press(&mut h, unit, true);
        tick(&mut h, unit, TagFormat::Halo3);
        tick(&mut h, unit, TagFormat::Halo3);
        assert!(h.applied.is_empty());
    }

    #[test]
    fn a_halo_2_turret_a_turret_off_the_rule_and_an_unseated_unit_detach_nothing() {
        // Halo 2's definition: no rule claims it.
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo2);
        }
        assert!(h.applied.is_empty());
        // A turret the rule does not name.
        h.path = Some("warthog".into());
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        assert!(h.applied.is_empty());
        // Not seated.
        h.path = Some("turret".into());
        h.rec(unit).set_unit_field(UnitPart::SEAT, -1);
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        assert!(h.applied.is_empty());
        // Not a player's.
        h.rec(unit).set_unit_field(UnitPart::SEAT, 0);
        h.rec(unit).set_unit_field(UnitPart::PLAYER, Datum::NONE);
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        assert!(h.applied.is_empty());
    }

    #[test]
    fn the_held_count_is_the_unit_records_and_a_release_clears_it() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        tick(&mut h, unit, TagFormat::Halo3);
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 2, "a save of the record carries it");
        // A copy of the record (a restore) goes on from there.
        let saved = h.rec(unit).clone();
        press(&mut h, unit, false);
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 0);
        *h.rec(unit) = saved;
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.applied.len(), 1, "the third tick of the restored count detaches");
    }

    #[test]
    fn halo_2_and_a_released_button_leave_the_record_untouched() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        let before = h.rec(unit).clone();
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo2);
        }
        assert_eq!(h.rec(unit).body, before.body);
        press(&mut h, unit, false);
        let before = h.rec(unit).clone();
        for _ in 0..5 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        assert_eq!(h.rec(unit).body, before.body);
    }

    #[test]
    fn a_tap_released_before_the_hold_leaves_the_seat_and_a_hold_does_not() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        tick(&mut h, unit, TagFormat::Halo3);
        tick(&mut h, unit, TagFormat::Halo3);
        assert!(h.exits.is_empty(), "held: the seat's exit waits");
        press(&mut h, unit, false);
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.exits, [unit], "released at 2 of 3 ticks: the held-back exit runs");
        assert!(h.applied.is_empty());
        // Held for the whole time: the detach, and no exit.
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        for _ in 0..3 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        press(&mut h, unit, false);
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.applied.len(), 1);
        assert!(h.exits.is_empty(), "a release after the detach is not a tap");
    }

    #[test]
    fn a_press_the_players_tick_held_back_leaves_on_the_next_tick_if_no_action_is_seen() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        press(&mut h, unit, false);
        assert!(detach::suppress_exit_with(&mut h.table, unit, &rules(), |_| MovementModel::Halo3, |_| Some("turret".into())));
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 1);
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.exits, [unit]);
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 0);
    }

    #[test]
    fn a_seat_without_allows_exit_and_detach_exits_as_a_tap_and_never_detaches() {
        let mut h = Host::default();
        h.seat_word = Some(0);
        let (unit, _) = seated(&mut h);
        // The players' seam held the press back; the seat does not detach, so
        // the exit it held runs on the next tick.
        assert!(detach::suppress_exit_with(&mut h.table, unit, &rules(), |_| MovementModel::Halo3, |_| Some("turret".into())));
        tick(&mut h, unit, TagFormat::Halo3);
        assert_eq!(h.exits, [unit]);
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 0);
        // Held on, it never detaches.
        for _ in 0..6 {
            tick(&mut h, unit, TagFormat::Halo3);
        }
        assert!(h.applied.is_empty());
    }

    #[test]
    fn only_a_detachable_turret_seat_holds_the_exit_back() {
        let mut h = Host::default();
        let (unit, _) = seated(&mut h);
        let hold = |h: &mut Host, f: TagFormat, path: &'static str| {
            detach::suppress_exit_with(&mut h.table, unit, &rules(), move |_| MovementModel::of_format(f), |_| Some(path.into()))
        };
        assert!(!hold(&mut h, TagFormat::Halo2, "turret"), "Halo 2 has no rule");
        assert!(!hold(&mut h, TagFormat::Halo3, "warthog"), "a vehicle the rule does not name");
        assert_eq!(h.rec(unit).unit_field(UnitPart::DETACH_TICKS), 0);
        h.rec(unit).set_unit_field(UnitPart::SEAT, -1);
        assert!(!hold(&mut h, TagFormat::Halo3, "turret"), "not seated");
        h.rec(unit).set_unit_field(UnitPart::SEAT, 0);
        h.rec(unit).set_unit_field(UnitPart::PLAYER, Datum::NONE);
        assert!(!hold(&mut h, TagFormat::Halo3, "turret"), "not a player's");
    }
}
