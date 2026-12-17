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

// The bank includes a central alternative to the spread-out guard posts.
const BANK: [Point; 7] = [
    [-4., -10., 0.],
    [4., -10., 0.],
    [-3., -10., 0.],
    [3., -10., 0.],
    [-2., -10., 0.],
    [2., -10., 0.],
    [0., -10., 0.],
];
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
            .put_u32(scnr + scenario::SQUADS.0, 2)
            .put_u32(scnr + scenario::SQUADS.0 + 4, squad)
            .put_u32(scnr + scenario::CHARACTER_PALETTE.0, 2)
            .put_u32(scnr + scenario::CHARACTER_PALETTE.0 + 4, 0x15000)
            .put_u32(scnr + 0x168, 1)
            .put_u32(scnr + 0x16c, zone)
            .put_u32(zone + 0x28, BANK.len() as u32 + 1)
            .put_u32(zone + 0x2c, positions);
        for (i, name) in [NAME, "ford_grunts"].into_iter().enumerate() {
            let row = squad + i as u32 * scenario::SQUADS.1;
            m.put(row, name.as_bytes())
                .put_u16(row + scenario::SQUAD_TEAM, 3)
                .put_u16(row + scenario::SQUAD_CHARACTER, i as u16)
                .put_u32(row + scenario::SQUAD_STARTS.0, 1)
                .put_u32(
                    row + scenario::SQUAD_STARTS.0 + 4,
                    0x14000 + i as u32 * 0x100,
                )
                .put_u32(
                    0x15004 + i as u32 * scenario::CHARACTER_PALETTE.1,
                    0x9333_0000 + i as u32,
                );
        }
        for (i, p) in BANK.into_iter().chain([FORWARD]).enumerate() {
            let at = positions + i as u32 * 0x20;
            m.put_u16(at + POSITION_AREA, u16::from(p == FORWARD));
            for (j, v) in p.into_iter().enumerate() {
                m.put_f32(at + 4 * j as u32, v);
            }
        }
        let actors = fake::datums::<Actor>(&mut m, 0x20000, 6);
        m.put_u32(global::ACTORS.base, actors.array.addr);
        let calls = calls::shared();
        calls::lock(&calls).arm();
        let mut f = Self {
            m,
            human,
            ford: Ford {
                epoch: Some(1),
                ..Ford::default()
            },
            calls,
        };
        f.tick(0);
        f.spawn(Troop::Elite);
        for tick in 1..=31 {
            f.tick(tick);
        }
        assert_eq!(f.ford.members.len(), 2);
        assert_eq!(f.ford.grunts, Some(1));
        assert_eq!(f.ford.posts, BANK);
        f
    }

    fn tick(&mut self, tick: u64) {
        self.ford.advance(&mut self.m, &self.calls, tick).unwrap();
    }

    fn quiet(&mut self, ticks: std::ops::Range<u64>) {
        for tick in ticks {
            self.tick(tick);
            assert!(
                !calls::lock(&self.calls).has_pending(),
                "unexpected call at {tick}"
            );
            assert!(!self.ford.awarded, "premature clear at {tick}");
        }
    }

    fn defeat(&mut self, i: usize) {
        let unit = DatumHandle(self.ford.members[i].unit);
        let (_, b) = objects::get(&self.m, unit).unwrap().unwrap();
        b.set_damage_flags(&mut self.m, DEPLETED).unwrap();
    }

    fn spawn(&mut self, expected: Troop) {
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
        assert_eq!(*squad, u16::from(expected == Troop::Grunt));
        if self.ford.members.is_empty() {
            assert_eq!(points, &BANK[..2]);
        } else {
            assert_eq!(points.len(), 1);
            assert!(BANK.contains(&points[0]));
            assert!(native::clear_drop(&self.m, points[0]).is_ok());
            assert!(self.ford.wave.as_ref().unwrap().grounded);
        }
        let actors = Datums::<Actor>::at(0x20000);
        let units = objects::array(&self.m).unwrap().unwrap();
        for &at in points {
            let (id, actor) = fake::push(&mut self.m, &actors);
            let (handle, header) = fake::push(&mut self.m, &units);
            let b = Object::at(0x30000 + 0x1000 * u32::from(id.index()));
            self.m.map(b.addr, Unit::SIZE);
            actor.set_unit(&mut self.m, Some(handle)).unwrap();
            actor
                .set_character(
                    &mut self.m,
                    Some(DatumHandle(0x9333_0000 + u32::from(*squad))),
                )
                .unwrap();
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

    fn land(&mut self, number: u8, first: u64, interval: u64, troops: [Troop; 2]) {
        let start = self.ford.members.len();
        self.tick(first);
        self.spawn(troops[0]);
        self.quiet(first + 1..first + interval);
        assert_eq!(self.ford.delivered, number - 1);
        self.tick(first + interval);
        self.spawn(troops[1]);
        assert_eq!(self.ford.delivered, number - 1);
        self.tick(first + interval + 1);
        assert!(!self.ford.awarded);
        assert_eq!(self.ford.delivered, number);
        assert_eq!(self.ford.members.len(), start + 2);
        for (guard, troop) in self.ford.members[start..].iter().zip(troops) {
            assert_eq!(guard.wave, number);
            assert_eq!(guard.troop, troop);
            assert!(!guard.defeated);
        }
    }
}

#[test]
fn double_clear_waits_for_two_elite_waves_and_a_verified_final_defeat() {
    let mut f = Fight::new();
    f.defeat(0);
    f.defeat(1);
    f.quiet(32..62);
    let status = f.ford.status(1, 1).unwrap();
    assert_eq!(status["alive"], 0);
    assert_eq!(status["wave"]["launch_at"], 62);
    assert_eq!(status["pace"]["earned"], true);
    assert_eq!(f.human.shield(&f.m).unwrap(), 1.);
    f.land(1, 62, 15, [Troop::Elite; 2]);
    f.quiet(79..86);
    assert!(f.ford.wave.is_none());

    f.defeat(2);
    f.tick(86);
    assert_eq!(f.ford.wave.as_ref().unwrap().launch_at, 116);
    f.defeat(3);
    f.quiet(87..116);
    assert_eq!(f.ford.defeats(), 4);
    assert_eq!(f.human.shield(&f.m).unwrap(), 1.);
    f.land(2, 116, 15, [Troop::Elite; 2]);
    f.defeat(4);
    f.tick(133);
    assert_eq!(f.ford.phase(), "active");
    assert_eq!(f.human.shield(&f.m).unwrap(), 1.);
    f.defeat(5);
    f.tick(134);
    assert_eq!(f.ford.phase(), "complete");
    assert_eq!(f.human.shield(&f.m).unwrap(), state::SHIELD_MAX as f32);

    // This fake campaign has neither flight binding nor loaded supply tags.
    // The failed delivery must not imply a pickup, retry or undo the clear.
    let errors = f.ford.flight_errors.len();
    assert!(
        f.ford
            .flight_errors
            .iter()
            .any(|e| e.contains("supply tag"))
    );
    assert!(f.ford.error.is_none());
    assert!(f.ford.pod.weapon().is_none());
    f.human.set_shield(&mut f.m, 0.75).unwrap();
    for tick in 135..=360 {
        f.tick(tick);
        assert!(!calls::lock(&f.calls).has_pending());
    }
    assert_eq!(f.ford.flight_errors.len(), errors);
    assert_eq!(f.ford.members.len(), 6);
    assert_eq!(f.ford.delivered, 2);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.75);
}

#[test]
fn mixed_wave_waits_for_a_defeat_in_its_own_detail_before_the_next_launch() {
    let mut f = Fight::new();
    f.human.set_health(&mut f.m, 0.8).unwrap();
    f.defeat(0);
    f.quiet(32..122);
    f.land(1, 122, 24, [Troop::Grunt, Troop::Elite]);
    f.defeat(1);
    f.quiet(148..155);
    assert!(f.ford.wave.is_none());
    f.defeat(2);
    f.tick(155);
    assert_eq!(f.ford.wave.as_ref().unwrap().number, 2);
    assert_eq!(f.ford.wave.as_ref().unwrap().launch_at, 245);
    assert!(!f.ford.pace.earned());
}

#[test]
fn injury_after_request_delays_the_wave_and_relief_keeps_both_grunts() {
    let mut f = Fight::new();
    f.defeat(0);
    f.tick(32);
    assert_eq!(f.ford.wave.as_ref().unwrap().launch_at, 62);
    f.human.set_health(&mut f.m, 0.3).unwrap();
    f.human.set_shield(&mut f.m, 0.1).unwrap();
    f.quiet(33..93);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.1);
    f.tick(93);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.6);
    assert_eq!(f.ford.wave.as_ref().unwrap().launch_at, 242);
    f.human.set_shield(&mut f.m, 0.1).unwrap();
    f.quiet(94..242);
    assert_eq!(f.human.shield(&f.m).unwrap(), 0.1);
    f.land(1, 242, 40, [Troop::Grunt; 2]);
}

#[test]
fn drop_reuses_a_defeated_guards_post_but_does_not_change_native_start_checks() {
    let mut f = Fight::new();
    assert!(native::clear_drop(&f.m, BANK[0]).is_err());
    f.defeat(0);
    assert!(native::clear_post(&f.m, BANK[0]).is_err());
    assert!(native::clear_drop(&f.m, BANK[0]).is_ok());
    assert!(native::clear_drop(&f.m, BANK[1]).is_err());
}

#[test]
fn grounded_wave_waits_until_a_vehicle_leaves_the_bank() {
    let mut f = Fight::new();
    let units = objects::array(&f.m).unwrap().unwrap();
    let (_, header) = fake::push(&mut f.m, &units);
    let vehicle = Object::at(0x50000);
    f.m.map(vehicle.addr, 0x400);
    header.set_body(&mut f.m, vehicle.addr).unwrap();
    header.set_kind(&mut f.m, objects::VEHICLE).unwrap();
    vehicle
        .set(&mut f.m, Object::BOUND_CENTER, [0., -10., 0.])
        .unwrap();
    vehicle.set(&mut f.m, Object::BOUND_RADIUS, 5.).unwrap();
    f.defeat(0);
    f.defeat(1);
    f.quiet(32..180);
    let w = f.ford.wave.as_ref().unwrap();
    assert!(w.grounded && w.landed);
    assert_eq!(w.sent, 0);
    assert!(!f.ford.air.busy());
    vehicle
        .set(&mut f.m, Object::BOUND_CENTER, [20.; 3])
        .unwrap();
    f.land(1, 180, 15, [Troop::Elite; 2]);
}
