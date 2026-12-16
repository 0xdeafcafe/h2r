//! The equipment rules, the step over a host and the saved state against
//! hand-worked numbers (docs/games/h3/equipment.md). No tag or map is read:
//! the definition's root is a vector of words built here, and the host is a
//! fake that answers `near` with what the test says is in reach.

use sim_objects::equipment_steps::{
    Action, Body, Deploy, EquipmentStep, EquipmentStepHost, EquipmentSteps, Item, NoHost, Near, Refused, Surface, Use,
};
use sim_objects::movement::MovementModel;
use sim_tags::formats::TagFormat;
use sim_world::Store;

use super::params::{self, Kind, Params};
use super::rules::{self, TICKS_PER_SECOND, ticks};
use super::state::{ItemState, NO_TRIGGER};
use super::{Halo3Equipment, NO_STORE, NOT_HALO_3};
use crate::H3Store;

const OWNER: u32 = 0x8001_0001;
const ITEM: u32 = 0x8002_0002;
const ENEMY: u32 = 0x8003_0003;
const FRIEND: u32 = 0x8004_0004;
const SHOT: u32 = 0x8005_0005;

/// A definition's root: the words the step reads by offset.
struct Root(Vec<u32>);

impl Root {
    fn new(kind: Kind) -> Root {
        let mut r = Root(vec![0; 0x1c8 / 4]);
        r.0[(params::KIND_AT / 4) as usize] = kind as u32 | 1 << 16;
        r
    }

    fn float(mut self, at: u32, v: f32) -> Root {
        self.0[(at / 4) as usize] = v.to_bits();
        self
    }

    fn word_at(mut self, at: u32, v: u32) -> Root {
        self.0[(at / 4) as usize] = v;
        self
    }

    fn word(&self) -> impl Fn(u32) -> u32 + '_ {
        |at| self.0.get((at / 4) as usize).copied().unwrap_or(0)
    }
}

fn params(r: &Root) -> Params {
    Params::read(TagFormat::Halo3, &r.word()).expect("a Halo 3 kind")
}

fn item(position: [f32; 3]) -> Item {
    Item { handle: ITEM, definition: 0x77, owner: OWNER, position, up: [0.0, 0.0, 1.0] }
}

fn unit(handle: u32, position: [f32; 3], allied: bool) -> Near {
    Near {
        handle,
        body: Body::Unit,
        position,
        velocity: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        allied,
        shield: 1.0,
        health: 1.0,
    }
}

fn shot(handle: u32, position: [f32; 3], allied: bool) -> Near {
    Near { body: Body::Projectile, forward: [0.0; 3], ..unit(handle, position, allied) }
}

fn state(kind: Kind) -> ItemState {
    ItemState::new(ITEM, kind, OWNER)
}

/// Runs `n` ticks of `kind`'s item at the origin over the same neighbours,
/// returning what each tick answered.
fn run(p: &Params, s: &mut ItemState, near: &[Near], n: u32) -> Vec<Vec<Action>> {
    (0..n).map(|_| rules::tick(p, s, &item([0.0; 3]), near)).collect()
}

#[test]
fn the_extension_reads_a_halo_3_kind_and_nothing_else() {
    let r = Root::new(Kind::TripMine).float(params::ARM_TIME_AT, 2.0).float(params::TRIGGER_VELOCITY_AT, 0.5);
    let p = Params::read(TagFormat::Halo3, &r.word()).unwrap();
    assert_eq!((p.kind, p.charges, p.arm_time, p.trigger_velocity), (Kind::TripMine, 1, 2.0, 0.5));
    assert_eq!(Params::read(TagFormat::Halo2, &r.word()), None, "a Halo 2 definition has none");
    assert_eq!(Params::read(TagFormat::Halo1, &r.word()), None);
    assert_eq!(Params::read(TagFormat::Halo3, &|_| 0), None, "a pickup with no kind");
    assert_eq!(Params::read(TagFormat::Halo3, &|at| if at == params::KIND_AT { 77 } else { 0 }), None, "a code past the kinds");
    for code in 1..=9u16 {
        assert_eq!(Kind::from_code(code).map(|k| k as u16), Some(code));
    }
}

#[test]
fn only_the_custom_powerup_is_not_deployed() {
    for code in 1..=8u16 {
        assert!(Kind::from_code(code).unwrap().deployable(), "{code}");
    }
    assert!(!Kind::CustomPowerup.deployable());
    let r = Root::new(Kind::CustomPowerup);
    assert!(!Halo3Equipment.deployable(TagFormat::Halo3, &r.word()));
    let request = Use { unit: OWNER, position: [0.0; 3], forward: [1.0, 0.0, 0.0], surface: None, charges: 1 };
    assert_eq!(rules::deploy(&params(&r), &request), Err(Refused::NotDeployable));
}

#[test]
fn a_use_puts_the_item_in_front_of_the_unit_for_its_lifetime_and_takes_a_charge() {
    let request = Use { unit: OWNER, position: [1.0, 2.0, 0.0], forward: [0.0, 1.0, 0.0], surface: None, charges: 2 };
    let bubble = params(&Root::new(Kind::BubbleShield));
    let got = rules::deploy(&bubble, &request).unwrap();
    assert_eq!(got.position, [1.0, 2.0 + rules::PLACE_DISTANCE, 0.0]);
    assert_eq!(got.up, [0.0, 0.0, 1.0]);
    assert_eq!(got.lifetime, 450, "the kind's 15 seconds");
    assert_eq!(got.charges, 1);
    let tagged = params(&Root::new(Kind::BubbleShield).float(params::DURATION_AT, 4.0).float(params::MINIMUM_DEPLOYMENT_DISTANCE_AT, 1.5));
    let got = rules::deploy(&tagged, &request).unwrap();
    assert_eq!((got.lifetime, got.position), (120, [1.0, 3.5, 0.0]), "the tag's duration and distance");
    assert_eq!(rules::deploy(&bubble, &Use { charges: 0, ..request }), Err(Refused::NoCharges));
}

#[test]
fn a_trip_mine_sticks_to_the_surface_the_aim_meets() {
    let mine = params(&Root::new(Kind::TripMine));
    let mut request = Use { unit: OWNER, position: [0.0; 3], forward: [1.0, 0.0, 0.0], surface: None, charges: 1 };
    assert_eq!(rules::deploy(&mine, &request), Err(Refused::NoSurface));
    request.surface = Some(Surface { position: [2.0, 0.0, 1.0], normal: [-1.0, 0.0, 0.0] });
    let got = rules::deploy(&mine, &request).unwrap();
    assert_eq!(got, Deploy { position: [2.0, 0.0, 1.0], up: [-1.0, 0.0, 0.0], lifetime: 0, charges: 0 });
}

#[test]
fn a_bubble_stops_an_enemys_shot_and_lets_an_allys_through() {
    let p = params(&Root::new(Kind::BubbleShield));
    let mut s = state(Kind::BubbleShield);
    let near = [shot(SHOT, [0.5, 0.0, 0.0], false), shot(SHOT + 1, [0.5, 0.0, 0.0], true), shot(SHOT + 2, [5.0, 0.0, 0.0], false)];
    let out = rules::tick(&p, &mut s, &item([0.0; 3]), &near);
    assert_eq!(out, [Action::Stop { projectile: SHOT, detonate: false }]);
}

#[test]
fn a_bubble_scales_the_recharge_of_the_allies_inside_when_the_tag_has_scales() {
    let near = [unit(FRIEND, [0.2, 0.0, 0.0], true), unit(ENEMY, [0.2, 0.0, 0.0], false)];
    let plain = params(&Root::new(Kind::BubbleShield));
    assert!(rules::tick(&plain, &mut state(Kind::BubbleShield), &item([0.0; 3]), &near).is_empty());
    let r = Root::new(Kind::BubbleShield)
        .float(params::RECHARGE_AT, 0.5)
        .float(params::RECHARGE_AT + 4, 2.0)
        .float(params::RECHARGE_AT + 8, 1.0);
    let out = rules::tick(&params(&r), &mut state(Kind::BubbleShield), &item([0.0; 3]), &near);
    assert_eq!(out, [Action::ScaleRecharge { unit: FRIEND, delay: 0.5, rate: 2.0, ceiling: 1.0 }]);
}

#[test]
fn an_item_expires_at_its_lifetime() {
    let p = params(&Root::new(Kind::Regenerator).float(params::DURATION_AT, 1.0));
    let mut s = state(Kind::Regenerator);
    let outs = run(&p, &mut s, &[], 30);
    assert!(outs[..29].iter().all(Vec::is_empty));
    assert_eq!(outs[29], [Action::Expire]);
    assert_eq!(s.age, 30);
}

#[test]
fn a_regenerator_heals_the_allies_that_are_hurt() {
    let p = params(&Root::new(Kind::Regenerator));
    let hurt = Near { shield: 0.4, health: 0.5, ..unit(FRIEND, [0.5, 0.0, 0.0], true) };
    let shield_only = Near { shield: 0.4, ..unit(OWNER, [0.5, 0.0, 0.0], true) };
    let whole = unit(OWNER + 1, [0.5, 0.0, 0.0], true);
    let foe = Near { shield: 0.1, ..unit(ENEMY, [0.5, 0.0, 0.0], false) };
    let far = Near { shield: 0.1, ..unit(FRIEND + 1, [9.0, 0.0, 0.0], true) };
    let out = rules::tick(&p, &mut state(Kind::Regenerator), &item([0.0; 3]), &[hurt, shield_only, whole, foe, far]);
    let dt = 1.0 / TICKS_PER_SECOND;
    assert_eq!(
        out,
        [
            Action::Heal { unit: FRIEND, shield: rules::REGEN_SHIELD_PER_SECOND * dt, health: rules::REGEN_HEALTH_PER_SECOND * dt },
            Action::Heal { unit: OWNER, shield: rules::REGEN_SHIELD_PER_SECOND * dt, health: 0.0 },
        ]
    );
}

#[test]
fn a_power_drain_drains_only_enemies_that_have_a_shield() {
    let p = params(&Root::new(Kind::PowerDrain));
    let bare = Near { shield: 0.0, ..unit(ENEMY + 1, [0.5, 0.0, 0.0], false) };
    let near = [unit(ENEMY, [0.5, 0.0, 0.0], false), unit(FRIEND, [0.5, 0.0, 0.0], true), bare];
    let out = rules::tick(&p, &mut state(Kind::PowerDrain), &item([0.0; 3]), &near);
    assert_eq!(out, [Action::DrainShield { unit: ENEMY, fraction: rules::DRAIN_PER_SECOND * (1.0 / TICKS_PER_SECOND) }]);
}

#[test]
fn a_mine_arms_then_trips_on_an_enemy_and_blasts_its_trigger_time_later() {
    let r = Root::new(Kind::TripMine)
        .float(params::ARM_TIME_AT, 1.0)
        .float(params::TRIGGER_TIME_AT, 0.5)
        .float(params::TRIGGER_VELOCITY_AT, 1.0);
    let p = params(&r);
    let mut s = state(Kind::TripMine);
    let walker = Near { velocity: [2.0, 0.0, 0.0], ..unit(ENEMY, [0.2, 0.0, 0.0], false) };
    // Unarmed for the first 29 ticks (age 1..=29): nothing trips.
    let outs = run(&p, &mut s, &[walker], 29);
    assert!(outs.iter().all(Vec::is_empty));
    assert_eq!(s.trigger, NO_TRIGGER);
    // Armed on tick 30: the walker trips it, fifteen ticks (0.5 s) to the blast.
    assert!(rules::tick(&p, &mut s, &item([0.0; 3]), &[walker]).is_empty());
    assert_eq!(s.trigger, 15);
    let outs = run(&p, &mut s, &[], 15);
    assert!(outs[..14].iter().all(Vec::is_empty));
    assert_eq!(outs[14], [Action::Detonate]);
}

#[test]
fn a_mine_is_not_tripped_by_an_ally_a_slow_enemy_or_one_out_of_reach() {
    let r = Root::new(Kind::TripMine).float(params::TRIGGER_VELOCITY_AT, 1.0);
    let p = params(&r);
    let mut s = state(Kind::TripMine);
    let ally = Near { velocity: [3.0, 0.0, 0.0], ..unit(FRIEND, [0.1, 0.0, 0.0], true) };
    let slow = Near { velocity: [0.5, 0.0, 0.0], ..unit(ENEMY, [0.1, 0.0, 0.0], false) };
    let far = Near { velocity: [3.0, 0.0, 0.0], ..unit(ENEMY + 1, [4.0, 0.0, 0.0], false) };
    for out in run(&p, &mut s, &[ally, slow, far], 40) {
        assert!(out.is_empty());
    }
    assert_eq!(s.trigger, NO_TRIGGER);
}

#[test]
fn a_mine_with_no_trigger_time_blasts_at_once_and_one_with_a_self_destruct_blasts_alone() {
    let walker = Near { velocity: [1.0, 0.0, 0.0], ..unit(ENEMY, [0.1, 0.0, 0.0], false) };
    let p = params(&Root::new(Kind::TripMine));
    assert_eq!(rules::tick(&p, &mut state(Kind::TripMine), &item([0.0; 3]), &[walker]), [Action::Detonate]);
    let timed = params(&Root::new(Kind::TripMine).float(params::SELF_DESTRUCT_TIME_AT, 1.0));
    let outs = run(&timed, &mut state(Kind::TripMine), &[], 30);
    assert!(outs[..29].iter().all(Vec::is_empty));
    assert_eq!(outs[29], [Action::Detonate]);
}

#[test]
fn a_grav_lift_pushes_units_in_its_column_up_to_a_speed() {
    let p = params(&Root::new(Kind::GravLift));
    let inside = unit(FRIEND, [0.1, 0.0, 1.0], true);
    let rising = Near { velocity: [0.0, 0.0, 3.9], ..unit(ENEMY, [0.0, 0.0, 1.0], false) };
    let topped = Near { velocity: [0.0, 0.0, 4.5], ..unit(ENEMY + 1, [0.0, 0.0, 1.0], false) };
    let beside = unit(OWNER, [1.0, 0.0, 1.0], true);
    let above = unit(OWNER + 1, [0.0, 0.0, 3.0], true);
    let below = unit(OWNER + 2, [0.0, 0.0, -0.5], true);
    let out = rules::tick(&p, &mut state(Kind::GravLift), &item([0.0; 3]), &[inside, rising, topped, beside, above, below]);
    let push = rules::LIFT_ACCELERATION * (1.0 / TICKS_PER_SECOND);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0], Action::Impulse { unit: FRIEND, velocity: [0.0, 0.0, push] });
    let Action::Impulse { unit: u, velocity } = out[1] else { panic!("an impulse") };
    assert_eq!(u, ENEMY);
    assert!((velocity[2] - (rules::LIFT_SPEED - 3.9)).abs() < 1e-5, "the push stops at the speed: {velocity:?}");
    assert!(rules::reach(&p) > rules::LIFT_HEIGHT, "the host reads the whole column");
}

#[test]
fn a_flare_flashes_once_whitening_units_that_face_it_by_their_nearness() {
    let p = params(&Root::new(Kind::Flare));
    let mut s = state(Kind::Flare);
    // The flare sits at the origin; a unit at -1 looking +x faces it, one at +1 looks away.
    let facing = unit(FRIEND, [-1.0, 0.0, 0.0], true);
    let away = unit(ENEMY, [1.0, 0.0, 0.0], false);
    let far = unit(ENEMY + 1, [-9.0, 0.0, 0.0], false);
    let fuse = ticks(rules::FLARE_FUSE_SECONDS);
    let outs = run(&p, &mut s, &[facing, away, far], fuse);
    assert!(outs[..fuse as usize - 1].iter().all(Vec::is_empty));
    let strength = 1.0 - 1.0 / rules::FLARE_RADIUS;
    assert_eq!(outs[fuse as usize - 1], [Action::Blind { unit: FRIEND, ticks: ticks(rules::FLARE_BLIND_SECONDS * strength), strength }]);
    assert!(s.fired);
    // It flashes once, and goes after its afterglow.
    let rest = run(&p, &mut s, &[facing], ticks(rules::FLARE_AFTERGLOW_SECONDS));
    assert!(rest[..rest.len() - 1].iter().all(Vec::is_empty));
    assert_eq!(rest.last().unwrap(), &[Action::Expire]);
}

#[test]
fn a_jammer_blanks_the_trackers_of_enemies_in_its_noise_each_tick() {
    let r = Root::new(Kind::Jammer).float(params::NOISE_RADIUS_AT, 2.0);
    let p = params(&r);
    let near = [unit(ENEMY, [1.0, 0.0, 0.0], false), unit(FRIEND, [1.0, 0.0, 0.0], true), unit(ENEMY + 1, [3.0, 0.0, 0.0], false)];
    for out in run(&p, &mut state(Kind::Jammer), &near, 3) {
        assert_eq!(out, [Action::Jam { unit: ENEMY, ticks: rules::JAM_TICKS }]);
    }
}

#[test]
fn instant_cover_spawns_its_cover_once_and_goes_at_its_duration() {
    let r = Root::new(Kind::InstantCover)
        .float(params::SPAWN_RADIUS_AT, 1.5)
        .float(params::SPAWN_VELOCITY_AT, 2.0)
        .float(params::DURATION_AT, 1.0)
        .word_at(params::SPAWNED_OBJECT_AT, 0x6001_0042);
    let p = params(&r);
    let mut s = state(Kind::InstantCover);
    let outs = run(&p, &mut s, &[], 30);
    assert_eq!(outs[0], [Action::SpawnCover { object: 0x6001_0042, radius: 1.5, velocity: 2.0 }]);
    assert!(outs[1..29].iter().all(Vec::is_empty));
    assert_eq!(outs[29], [Action::Expire]);
}

#[test]
fn the_custom_powerup_does_nothing_deployed() {
    let p = params(&Root::new(Kind::CustomPowerup));
    assert!(run(&p, &mut state(Kind::CustomPowerup), &[unit(FRIEND, [0.0; 3], true)], 5).iter().all(Vec::is_empty));
}

/// A host holding the `H3` store and answering `near` with a fixed list.
struct Host {
    h3: H3Store,
    near: Vec<Near>,
    asked: Vec<(u32, [f32; 3], f32)>,
}

impl Host {
    fn new(near: Vec<Near>) -> Host {
        Host { h3: H3Store::new(), near, asked: Vec::new() }
    }
}

impl EquipmentStepHost for Host {
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store> {
        (kind == crate::store::KIND).then_some(&mut self.h3 as &mut dyn Store)
    }
    fn near(&mut self, owner: u32, center: [f32; 3], radius: f32) -> Vec<Near> {
        self.asked.push((owner, center, radius));
        self.near.clone()
    }
}

#[test]
fn the_step_starts_an_item_ticks_it_and_forgets_it() {
    let r = Root::new(Kind::PowerDrain);
    let mut host = Host::new(vec![unit(ENEMY, [0.5, 0.0, 0.0], false)]);
    let step = Halo3Equipment;
    let here = item([0.0; 3]);
    // A pickup that never deployed does nothing and asks the host nothing.
    assert_eq!(step.tick(TagFormat::Halo3, &r.word(), &here, &mut host), Ok(Vec::new()));
    assert!(host.asked.is_empty());
    step.deployed(TagFormat::Halo3, &r.word(), &here, &mut host).unwrap();
    assert_eq!(host.h3.equipment(ITEM), Some(&ItemState::new(ITEM, Kind::PowerDrain, OWNER)));
    let out = step.tick(TagFormat::Halo3, &r.word(), &here, &mut host).unwrap();
    assert_eq!(out, [Action::DrainShield { unit: ENEMY, fraction: rules::DRAIN_PER_SECOND * (1.0 / TICKS_PER_SECOND) }]);
    assert_eq!(host.asked, [(OWNER, [0.0; 3], rules::DRAIN_RADIUS)]);
    assert_eq!(host.h3.equipment(ITEM).unwrap().age, 1, "the tick's state is kept");
    step.forget(ITEM, &mut host);
    assert_eq!(host.h3.equipment(ITEM), None);
}

#[test]
fn the_step_gaps_without_a_store_and_ignores_another_games_definition() {
    let r = Root::new(Kind::Jammer);
    let step = Halo3Equipment;
    let here = item([0.0; 3]);
    assert_eq!(step.deployed(TagFormat::Halo3, &r.word(), &here, &mut NoHost), Err(NO_STORE));
    assert_eq!(step.tick(TagFormat::Halo3, &r.word(), &here, &mut NoHost), Err(NO_STORE));
    let mut host = Host::new(Vec::new());
    assert_eq!(step.deployed(TagFormat::Halo3, &|_| 0, &here, &mut host), Err(NOT_HALO_3));
    assert_eq!(step.tick(TagFormat::Halo2, &r.word(), &here, &mut host), Ok(Vec::new()));
    let request = Use { unit: OWNER, position: [0.0; 3], forward: [1.0, 0.0, 0.0], surface: None, charges: 1 };
    assert_eq!(step.deploy(TagFormat::Halo2, &r.word(), &request, &mut host), Ok(Err(Refused::NotDeployable)));
    assert!(step.deploy(TagFormat::Halo3, &r.word(), &request, &mut host).unwrap().is_ok());
}

#[test]
fn the_registered_step_claims_halo_3_and_runs_under_its_model_only() {
    let mut steps = EquipmentSteps::default();
    crate::seam::register_equipment_in(&mut steps);
    // The shared router (`sim_objects::bridge`): Halo 3's data under Halo
    // 3's model runs the step; any other pair is a gap here (no Halo 2 entry).
    let route = |want, data| format!("{:?}", steps.route(want, data));
    assert_eq!(route(MovementModel::Halo3, MovementModel::Halo3), "Step(halo3)");
    assert!(route(MovementModel::Halo2, MovementModel::Halo3).starts_with("Gap"));
    assert!(route(MovementModel::Halo3, MovementModel::Halo2).starts_with("Gap"));
}

fn world_of(items: impl IntoIterator<Item = ItemState>) -> sim_world::World {
    let mut s = H3Store::new();
    for i in items {
        s.start_equipment(i);
    }
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    world
}

fn tripped(handle: u32) -> ItemState {
    ItemState { age: 90, trigger: 4, fired: true, child: 0x6002_0007, ..ItemState::new(handle, Kind::TripMine, OWNER) }
}

#[test]
fn a_save_restores_the_deployed_items_byte_equal() {
    let world = world_of([ItemState::new(3, Kind::Flare, OWNER), tripped(9)]);
    let saved = world.save();
    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H3Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    assert_eq!(back.get::<H3Store>().equipment(9), Some(&tripped(9)));
    assert_ne!(world_of([ItemState::new(3, Kind::Flare, OWNER), ItemState { age: 91, ..tripped(9) }]).save(), saved);
}

#[test]
fn a_section_with_equipment_out_of_order_or_a_bad_item_is_refused() {
    let s = H3Store::new();
    let body = |items: &[ItemState]| {
        let mut w = sim_world::Writer::new();
        w.u32(0);
        w.u32(0);
        w.u32(0);
        w.u32(items.len() as u32);
        for i in items {
            i.write(&mut w);
        }
        w.u32(0);
        w.finish()
    };
    assert!(s.decode(crate::store::VERSION, &body(&[tripped(4), tripped(5)])).is_ok());
    assert!(s.decode(crate::store::VERSION, &body(&[tripped(5), tripped(4)])).is_err());
    assert!(s.decode(crate::store::VERSION, &body(&[tripped(4), tripped(4)])).is_err());
    let mut bad = body(&[tripped(4)]);
    let kind_at = 12 + 4 + 4;
    bad[kind_at] = 0;
    assert!(s.decode(crate::store::VERSION, &bad).is_err(), "kind 0");
    let mut flag = body(&[tripped(4)]);
    let last = flag.len() - 9;
    flag[last] = 2;
    assert!(s.decode(crate::store::VERSION, &flag).is_err(), "a flag past 1");
}

#[test]
fn deleting_an_object_drops_its_equipment_state() {
    let mut s = H3Store::new();
    s.start_equipment(tripped(6));
    s.remove(6);
    assert_eq!(s.equipment(6), None);
    assert_eq!(s.equipment_items().count(), 0);
}

const POWERUP_DEF: u32 = 0x4455;

fn held(charges: i16) -> sim_objects::equipment_steps::Held {
    sim_objects::equipment_steps::Held { definition: POWERUP_DEF, charges }
}

#[test]
fn a_unit_takes_a_deployable_up_into_its_slot_and_holds_one_at_a_time() {
    let r = Root::new(Kind::Regenerator);
    let mut host = Host::new(Vec::new());
    let step = Halo3Equipment;
    assert_eq!(step.held(OWNER, &mut host), Ok(None));
    assert_eq!(step.pickup(TagFormat::Halo3, &r.word(), OWNER, POWERUP_DEF, &mut host), Ok(Ok(held(1))));
    assert_eq!(step.held(OWNER, &mut host), Ok(Some(held(1))));
    // A second pickup while holding is refused and changes nothing.
    assert_eq!(step.pickup(TagFormat::Halo3, &r.word(), OWNER, 0x9999, &mut host), Ok(Err(Refused::Holding)));
    assert_eq!(step.held(OWNER, &mut host), Ok(Some(held(1))));
    // Another unit has its own slot.
    assert_eq!(step.pickup(TagFormat::Halo3, &r.word(), FRIEND, POWERUP_DEF, &mut host), Ok(Ok(held(1))));
}

#[test]
fn a_pickup_takes_the_tags_charges_and_a_use_spends_them_until_the_slot_empties() {
    let mut r = Root::new(Kind::BubbleShield);
    r.0[(params::KIND_AT / 4) as usize] = Kind::BubbleShield as u32 | 3 << 16;
    let mut host = Host::new(Vec::new());
    let step = Halo3Equipment;
    assert_eq!(step.pickup(TagFormat::Halo3, &r.word(), OWNER, POWERUP_DEF, &mut host), Ok(Ok(held(3))));
    let request = Use { unit: OWNER, position: [0.0; 3], forward: [1.0, 0.0, 0.0], surface: None, charges: 3 };
    let deploy = step.deploy(TagFormat::Halo3, &r.word(), &request, &mut host).unwrap().unwrap();
    assert_eq!(deploy.charges, 2);
    step.spent(OWNER, deploy.charges, &mut host).unwrap();
    assert_eq!(step.held(OWNER, &mut host), Ok(Some(held(2))));
    step.spent(OWNER, 0, &mut host).unwrap();
    assert_eq!(step.held(OWNER, &mut host), Ok(None), "no charge left empties the slot");
}

#[test]
fn only_a_halo_3_deployable_is_taken_up_and_a_missing_store_is_a_gap() {
    let step = Halo3Equipment;
    let mut host = Host::new(Vec::new());
    let power = Root::new(Kind::CustomPowerup);
    assert_eq!(step.pickup(TagFormat::Halo3, &power.word(), OWNER, POWERUP_DEF, &mut host), Ok(Err(Refused::NotDeployable)));
    let bubble = Root::new(Kind::BubbleShield);
    assert_eq!(step.pickup(TagFormat::Halo2, &bubble.word(), OWNER, POWERUP_DEF, &mut host), Ok(Err(Refused::NotDeployable)));
    assert_eq!(step.pickup(TagFormat::Halo3, &bubble.word(), OWNER, POWERUP_DEF, &mut NoHost), Err(NO_STORE));
    assert_eq!(step.held(OWNER, &mut NoHost), Err(NO_STORE));
}

#[test]
fn the_slots_are_saved_and_a_deleted_unit_or_a_forgotten_one_drops_its_slot() {
    let mut s = H3Store::new();
    s.set_slot(OWNER, held(2));
    s.set_slot(FRIEND, held(1));
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    let saved = world.save();
    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H3Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    assert_eq!(back.get::<H3Store>().slot(OWNER).map(|s| s.charges), Some(2));
    let mut s = H3Store::new();
    s.set_slot(OWNER, held(2));
    s.remove(OWNER);
    assert!(s.slot(OWNER).is_none());
    let mut host = Host::new(Vec::new());
    host.h3.set_slot(OWNER, held(2));
    Halo3Equipment.forget(OWNER, &mut host);
    assert!(host.h3.slot(OWNER).is_none());
}

#[test]
fn a_section_with_slots_out_of_order_or_empty_is_refused() {
    let s = H3Store::new();
    let body = |slots: &[(u32, i16)]| {
        let mut w = sim_world::Writer::new();
        for _ in 0..4 {
            w.u32(0);
        }
        w.u32(slots.len() as u32);
        for (unit, charges) in slots {
            super::Slot { unit: *unit, definition: POWERUP_DEF, charges: *charges }.write(&mut w);
        }
        w.finish()
    };
    assert!(s.decode(crate::store::VERSION, &body(&[(4, 1), (5, 2)])).is_ok());
    assert!(s.decode(crate::store::VERSION, &body(&[(5, 1), (4, 2)])).is_err());
    assert!(s.decode(crate::store::VERSION, &body(&[(4, 1), (4, 2)])).is_err());
    assert!(s.decode(crate::store::VERSION, &body(&[(4, 0)])).is_err(), "no charge");
}

#[test]
fn a_cover_with_no_converted_object_asks_for_none() {
    // A tag reference that names nothing (all ones, or an unset word) is no object: the
    // host names the gap once and spawns nothing.
    for word in [u32::MAX, 0] {
        let p = params(&Root::new(Kind::InstantCover).word_at(params::SPAWNED_OBJECT_AT, word));
        assert_eq!(p.spawned_object, params::NO_OBJECT);
        let out = rules::tick(&p, &mut state(Kind::InstantCover), &item([0.0; 3]), &[]);
        assert!(matches!(out[..], [Action::SpawnCover { object: params::NO_OBJECT, .. }]));
    }
}

#[test]
fn a_regenerator_with_recharge_scales_speeds_the_shield_and_heals_the_body_itself() {
    let mut hurt = unit(FRIEND, [0.2, 0.0, 0.0], true);
    hurt.shield = 0.5;
    hurt.health = 0.5;
    let near = [hurt, unit(ENEMY, [0.2, 0.0, 0.0], false)];
    let r = Root::new(Kind::Regenerator)
        .float(params::RECHARGE_AT, 0.25)
        .float(params::RECHARGE_AT + 4, 3.0)
        .float(params::RECHARGE_AT + 8, 1.0);
    let out = rules::tick(&params(&r), &mut state(Kind::Regenerator), &item([0.0; 3]), &near);
    let dt = 1.0 / TICKS_PER_SECOND;
    let body = rules::REGEN_HEALTH_PER_SECOND * dt;
    assert_eq!(
        out,
        [
            Action::ScaleRecharge { unit: FRIEND, delay: 0.25, rate: 3.0, ceiling: 1.0 },
            Action::Heal { unit: FRIEND, shield: 0.0, health: body },
        ]
    );
    // A unit with a full shield is scaled no more; with no scales the regenerator's own rate stands.
    let mut full = unit(FRIEND, [0.2, 0.0, 0.0], true);
    full.health = 0.5;
    let out = rules::tick(&params(&r), &mut state(Kind::Regenerator), &item([0.0; 3]), &[full]);
    assert_eq!(out, [Action::Heal { unit: FRIEND, shield: 0.0, health: body }]);
    let plain = rules::tick(&params(&Root::new(Kind::Regenerator)), &mut state(Kind::Regenerator), &item([0.0; 3]), &[hurt]);
    assert_eq!(plain, [Action::Heal { unit: FRIEND, shield: rules::REGEN_SHIELD_PER_SECOND * dt, health: body }]);
}

const DOME: u32 = 0x6001_0099;

#[test]
fn every_deployed_kind_with_a_spawned_object_attaches_it_once_on_its_first_tick() {
    for kind in [Kind::BubbleShield, Kind::PowerDrain, Kind::Regenerator, Kind::TripMine, Kind::GravLift, Kind::Flare, Kind::Jammer] {
        let p = params(&Root::new(kind).word_at(params::SPAWNED_OBJECT_AT, DOME));
        let mut s = state(kind);
        let outs = run(&p, &mut s, &[], 3);
        assert_eq!(outs[0].first(), Some(&Action::Attach { object: DOME }), "{kind:?}");
        assert!(outs[1..].iter().flatten().all(|a| !matches!(a, Action::Attach { .. })), "{kind:?} attaches once");
    }
}

#[test]
fn a_kind_with_no_spawned_object_attaches_nothing_and_the_cover_spawns_its_own() {
    let bare = params(&Root::new(Kind::BubbleShield));
    assert!(run(&bare, &mut state(Kind::BubbleShield), &[], 3).iter().flatten().all(|a| !matches!(a, Action::Attach { .. })));
    let cover = params(&Root::new(Kind::InstantCover).word_at(params::SPAWNED_OBJECT_AT, DOME));
    let outs = run(&cover, &mut state(Kind::InstantCover), &[], 2);
    assert!(outs.iter().flatten().all(|a| !matches!(a, Action::Attach { .. })));
    assert!(matches!(outs[0][..], [Action::SpawnCover { .. }]));
}

#[test]
fn the_attached_bubble_still_stops_enemy_shots_and_the_mine_still_trips() {
    let bubble = params(&Root::new(Kind::BubbleShield).word_at(params::SPAWNED_OBJECT_AT, DOME));
    let outs = run(&bubble, &mut state(Kind::BubbleShield), &[shot(SHOT, [0.1, 0.0, 0.0], false)], 1);
    assert_eq!(outs[0], [Action::Attach { object: DOME }, Action::Stop { projectile: SHOT, detonate: false }]);
}

#[test]
fn the_step_keeps_the_spawned_object_and_names_it_when_the_item_ends() {
    let r = Root::new(Kind::GravLift).word_at(params::SPAWNED_OBJECT_AT, DOME);
    let mut host = Host::new(Vec::new());
    let step = Halo3Equipment;
    let here = item([0.0; 3]);
    // An item the step never saw owns nothing.
    step.attached(ITEM, DOME, &mut host);
    assert_eq!(step.children(ITEM, &mut host), Vec::<u32>::new());
    step.deployed(TagFormat::Halo3, &r.word(), &here, &mut host).unwrap();
    assert_eq!(step.children(ITEM, &mut host), Vec::<u32>::new());
    step.attached(ITEM, 0x6002_0001, &mut host);
    assert_eq!(step.children(ITEM, &mut host), [0x6002_0001]);
    step.forget(ITEM, &mut host);
    assert_eq!(step.children(ITEM, &mut host), Vec::<u32>::new());
}
