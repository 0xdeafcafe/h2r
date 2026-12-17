//! Exercise the real campaign ticker's placement queue and unit reads with
//! a synthetic scenario. The fixture supplies the engine's spawn responses.
use super::*;
use guest_layout::{
    Datum, Object, Unit,
    actor::Actor,
    global, points,
    testing::FakeGuest,
    view::{Datums, fake},
};

const BANK: [Point; 3] = [[-2., -10., 0.], [2., -10., 0.], [0., -10., 0.]];
const FORWARD: Point = [0., -3., 0.];

struct Fight {
    m: FakeGuest,
    human: objects::Body,
    ford: Ford,
    calls: Shared,
}

impl Fight {
    fn new() -> Self {
        let (mut m, human, _) = super::super::tests::roster(None);
        human.set_health(&mut m, 1.).unwrap();
        human.set_shield(&mut m, 1.).unwrap();
        let (scnr, squad, zone, positions) = (0x10000, 0x11000, 0x12000, 0x13000);
        m.put_u8(bots::lobby::NETWORKING, 0)
            .put_u32(points::SIM_GLOBALS.base, 0x18000)
            .put_u32(0x18008, 1)
            .put_u32(points::SCENARIO.base, scnr)
            .put_u32(scnr + scenario::SQUADS.0, 1)
            .put_u32(scnr + scenario::SQUADS.0 + 4, squad)
            .put(squad, NAME.as_bytes())
            .put_u16(squad + scenario::SQUAD_TEAM, 3)
            .put_u32(squad + scenario::SQUAD_STARTS.0, 1)
            .put_u32(squad + scenario::SQUAD_STARTS.0 + 4, 0x14000)
            .put_u32(scnr + 0x168, 1)
            .put_u32(scnr + 0x16c, zone)
            .put_u32(zone + 0x28, 4)
            .put_u32(zone + 0x2c, positions);
        for (i, p) in BANK.into_iter().chain([FORWARD]).enumerate() {
            let at = positions + i as u32 * 0x20;
            m.put_u16(at + POSITION_AREA, u16::from(p == FORWARD));
            for (j, v) in p.into_iter().enumerate() {
                m.put_f32(at + 4 * j as u32, v);
            }
        }
        let actors = fake::datums::<Actor>(&mut m, 0x20000, 4);
        m.put_u32(global::ACTORS.base, actors.array.addr);
        let calls = calls::shared();
        calls::lock(&calls).arm();
        let mut f = Self {
            m,
            human,
            ford: Ford::default(),
            calls,
        };
        f.look(-1.);
        f.tick(0);
        f.spawn(&BANK[..2]);
        for tick in 1..=31 {
            f.tick(tick);
        }
        assert_eq!(f.ford.members.len(), 2);
        f
    }

    fn tick(&mut self, tick: u64) {
        self.ford.advance(&mut self.m, &self.calls, tick).unwrap();
    }

    fn look(&mut self, y: f32) {
        self.m
            .put_f32(self.human.addr + agent::sim::possess::field::LOOKING + 4, y);
    }

    fn defeat(&mut self, i: usize) {
        let unit = DatumHandle(self.ford.members[i].unit);
        let (_, b) = objects::get(&self.m, unit).unwrap().unwrap();
        b.set_damage_flags(&mut self.m, DEPLETED).unwrap();
    }

    fn spawn(&mut self, expected: &[Point]) {
        let batch = calls::lock(&self.calls).drain();
        let [
            (
                ticket,
                Call::AiPlace {
                    squad,
                    points,
                    team: None,
                },
            ),
        ] = batch.as_slice()
        else {
            panic!("expected exactly one squad placement")
        };
        assert_eq!(points, expected);
        let actors = Datums::<Actor>::at(0x20000);
        let units = objects::array(&self.m).unwrap().unwrap();
        for &at in points {
            let (id, actor) = fake::push(&mut self.m, &actors);
            let (handle, header) = fake::push(&mut self.m, &units);
            let b = Object::at(0x30000 + 0x1000 * u32::from(id.index()));
            self.m.map(b.addr, Unit::SIZE);
            actor.set_unit(&mut self.m, Some(handle)).unwrap();
            actor.set_team(&mut self.m, 3).unwrap();
            actor.set_squad(&mut self.m, u32::from(*squad)).unwrap();
            header.set_body(&mut self.m, b.addr).unwrap();
            let u = b.as_unit();
            u.set(&mut self.m, Unit::ACTOR, Datum(id.raw())).unwrap();
            u.set(&mut self.m, Unit::PLAYER, Datum::NONE).unwrap();
            b.set(&mut self.m, Object::PARENT, Datum::NONE).unwrap();
            b.set(&mut self.m, Object::POSITION, at).unwrap();
            b.set(&mut self.m, Object::BOUND_CENTER, at).unwrap();
        }
        calls::lock(&self.calls).finish(*ticket, Ok(json!({"placed":points.len()})));
    }
}

#[test]
fn reserve_waits_out_of_sight_and_must_also_be_defeated_for_the_reward() {
    let mut f = Fight::new();
    f.defeat(0);
    f.tick(32);
    assert_eq!(f.ford.reserve_until, Some(122));
    assert!(!calls::lock(&f.calls).has_pending());
    f.look(1.);
    f.tick(33);
    assert_eq!(f.ford.phase(), "placing");
    f.spawn(&BANK[2..]);
    f.tick(34);
    assert_eq!(f.ford.members.len(), 3);
    f.defeat(1);
    f.tick(35);
    assert_eq!(f.human.shield(&f.m).unwrap(), 1.);
    assert_eq!(f.ford.phase(), "active");
    f.defeat(2);
    f.tick(36);
    assert_eq!(f.ford.phase(), "complete");
    assert_eq!(f.human.shield(&f.m).unwrap(), state::SHIELD_MAX as f32);
    f.human.set_shield(&mut f.m, 0.75).unwrap();
    f.tick(37);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.75);
}

#[test]
fn light_hit_cancels_the_waiting_guard_and_the_two_defeats_still_pay() {
    let mut f = Fight::new();
    f.defeat(0);
    f.tick(32);
    f.human.set_shield(&mut f.m, 0.95).unwrap();
    f.look(1.);
    f.tick(33);
    assert!(f.ford.reserve_until.is_none());
    assert!(!calls::lock(&f.calls).has_pending());
    f.defeat(1);
    f.tick(34);
    assert_eq!(f.human.shield(&f.m).unwrap(), state::SHIELD_MAX as f32);
}

#[test]
fn a_vehicle_on_the_only_free_post_keeps_the_road_clear_until_timeout() {
    let mut f = Fight::new();
    let units = objects::array(&f.m).unwrap().unwrap();
    let (_, header) = fake::push(&mut f.m, &units);
    let vehicle = Object::at(0x50000);
    f.m.map(vehicle.addr, 0x400);
    header.set_body(&mut f.m, vehicle.addr).unwrap();
    header.set_kind(&mut f.m, objects::VEHICLE).unwrap();
    vehicle
        .set(&mut f.m, Object::BOUND_CENTER, BANK[2])
        .unwrap();
    vehicle.set(&mut f.m, Object::BOUND_RADIUS, 1.).unwrap();
    f.look(1.);
    f.defeat(0);
    for tick in 32..=122 {
        f.tick(tick);
        assert_eq!(f.ford.reserve_until, Some(122));
        assert!(!calls::lock(&f.calls).has_pending());
    }
    vehicle
        .set(&mut f.m, Object::BOUND_CENTER, [20.; 3])
        .unwrap();
    f.tick(123);
    assert!(f.ford.reserve_until.is_none());
    assert!(!calls::lock(&f.calls).has_pending());
}

#[test]
fn sustained_damage_restores_shield_instead_of_sending_a_reserve() {
    let mut f = Fight::new();
    f.human.set_shield(&mut f.m, 0.1).unwrap();
    for tick in 32..92 {
        f.tick(tick);
        assert_eq!(f.human.shield(&f.m).unwrap(), 0.1);
    }
    f.tick(92);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.6);
    f.human.set_shield(&mut f.m, 1.).unwrap();
    f.look(1.);
    f.defeat(0);
    for tick in 93..=185 {
        f.tick(tick);
        assert!(!calls::lock(&f.calls).has_pending());
    }
}
