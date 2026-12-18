//! A steering marker for the drivable shoal and the way home from the island.
use super::*;
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SHOAL_Z};
use guest_layout::{Object, Unit, object::DEPLETED};

// End of the level turning strip under the lookout in Studio's island terrain.
const SADDLE_END: f32 = ISLAND_V + 11.;

impl Native {
    pub fn detour_guidance(
        &mut self,
        m: &dyn GuestMemory,
        local: Body,
        tick: u64,
        mainland: impl FnOnce() -> hud_kit::IncursionObjective,
    ) -> hud_kit::IncursionObjective {
        let target = self.crossing_target(m, local, tick);
        let mut cue = guidance(target, || self.lookout_guidance(m, local), mainland);
        if target.is_none()
            && let Some(drop) = self.reinforcement.reward(m, self.job.intent.start, local.at)
            && local.body.parent(m).ok() == Some(None)
        {
            mark_supply(&mut cue, local.at, drop);
        }
        cue
    }

    fn crossing_target(
        &mut self,
        m: &dyn GuestMemory,
        local: Body,
        tick: u64,
    ) -> Option<hud_kit::IncursionTarget> {
        let last = self.homeward.take();
        let v = local.at[1].abs();
        if v <= COAST_BOUNDS[3] || v > SADDLE_END {
            return None;
        }
        let velocity = driver_velocity(m, local.body)?;
        let walk = self.job.binding().ok()?;
        let side = walk.lookout_cache?[1].signum();
        let origin = 224. + 256. * f32::from(walk.index - 1);
        let mut last_tick = last
            .filter(|(driver, _)| *driver == local.unit)
            .map(|(_, t)| t);
        let marker = steer(origin, side, local.at, velocity, tick, &mut last_tick)?;
        self.homeward = last_tick.map(|t| (local.unit, t));
        Some(marker)
    }
}

// Keep the primary objective, alternate exits and capture progress intact.
// The pickup prompt takes over at arm's reach.
fn mark_supply(
    cue: &mut hud_kit::IncursionObjective,
    player: Point,
    (label, at): (&'static str, Point),
) {
    if cue.targets[1].is_none()
        && !cue.capture.is_some_and(|p| p > 0.)
        && at.into_iter().all(f32::is_finite)
        && distance2(at, player) >= 0.4 * 0.4
    {
        cue.targets[1] = crate::objective_hud::incursion("", Some(player), (label, at), None, None).targets[0];
    }
}

// A driver can reverse all the way home while still facing the island.
// The seated biped's own velocity stays close to zero in either direction.
fn driver_velocity(m: &dyn GuestMemory, rider: objects::Body) -> Option<Point> {
    let parent = rider.parent(m).ok()??;
    if Unit::at(rider.addr).seat(m).ok()? != 0 {
        return None;
    }
    let (objects::VEHICLE, vehicle) = objects::get(m, parent).ok()?? else {
        return None;
    };
    if vehicle.damage_flags(m).ok()? & DEPLETED != 0 || vehicle.parent(m).ok()?.is_some() {
        return None;
    }
    Object::at(vehicle.addr).velocity(m).ok()
}

// A crossing target on dry land means the driver is heading home.
// Sending them back up the ramp for a loose rifle contradicts that turn.
fn guidance(
    marker: Option<hud_kit::IncursionTarget>,
    lookout: impl FnOnce() -> Option<hud_kit::IncursionObjective>,
    mainland: impl FnOnce() -> hud_kit::IncursionObjective,
) -> hud_kit::IncursionObjective {
    let Some(marker) = marker else {
        return lookout().unwrap_or_else(mainland);
    };
    let mut cue = mainland();
    if cue.targets[1].is_none() && !cue.capture.is_some_and(|p| p > 0.) {
        cue.targets[1] = Some(marker);
    }
    cue
}

#[cfg(test)]
fn crossing(
    origin: f32,
    side: f32,
    at: Point,
    velocity: Point,
) -> Option<hud_kit::IncursionTarget> {
    steer(origin, side, at, velocity, 0, &mut None)
}

fn steer(
    origin: f32,
    side: f32,
    [x, y, z]: Point,
    velocity: Point,
    tick: u64,
    last_home: &mut Option<u64>,
) -> Option<hud_kit::IncursionTarget> {
    // The two offshore joins of Studio's sea_drive, check/sea.rs::crossing.
    const LAUNCH_U: f32 = 96.;
    let near = COAST_BOUNDS[3];
    let far = ISLAND_V - ISLAND_HALF;
    let v = y * side;
    let offset = x - (origin + ISLAND_U);
    let along = velocity[1] * side;
    if !velocity[0].is_finite() || !along.is_finite() {
        return None;
    }
    // On the landing a Warthog can yaw sideways for a moment. A skid
    // may retain an existing return cue, never initiate or renew one.
    let returning = if along.abs() > velocity[0].abs().max(0.5) {
        *last_home = (along < 0.).then_some(tick);
        along < 0.
    } else if v >= far
        && velocity[0].abs() > 0.5
        && last_home.is_some_and(|t| tick.checked_sub(t).is_some_and(|dt| dt <= 24))
    {
        true
    } else {
        *last_home = None;
        return None;
    };
    if v >= far {
        // A driver can remount well inland of the water. Stay within the
        // flat saddle and graded landing in ground/coast.rs::island.
        // Arriving drivers already have the lookout cue here.
        let half_width = if v > ISLAND_V + 3. { 2. } else { 6. };
        if !(returning
            && v <= SADDLE_END
            && offset.abs() <= half_width
            && (SHOAL_Z - 1.5..=2.5 + 1.5).contains(&z))
        {
            return None;
        }
    } else {
        let lane = origin + LAUNCH_U + (ISLAND_U - LAUNCH_U) * (v - near) / (far - near);
        if !(v > near && (x - lane).abs() <= ISLAND_HALF && (z - SHOAL_Z).abs() <= 1.5) {
            return None;
        }
    }
    let (label, u, end) = if !returning {
        ("Island landing", ISLAND_U, far)
    } else if v >= far && offset.hypot(v - far) > 3. {
        // The mainland lies west of the turn. Pointing directly at it
        // cuts across the reef. Aim between the rocks until the driver
        // reaches the shoal, including when reversing off the saddle.
        ("Shoal crossing", ISLAND_U, far)
    } else {
        ("Mainland beach", LAUNCH_U, near)
    };
    Some(hud_kit::IncursionTarget {
        label,
        at: [origin + u, side * end, SHOAL_Z],
        metres: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn supply_marker_keeps_the_objective_and_yields_to_an_exit_capture_or_pickup() {
        let player = [0.; 3];
        let mut cue = crate::objective_hud::incursion("Optional", None, ("Deck", [50.; 3]), None, None);
        let primary = cue.targets[0];
        let supply = ("Shotgun", [5., 0., 0.]);
        mark_supply(&mut cue, player, supply);
        assert_eq!(cue.targets[0], primary);
        assert_eq!(cue.targets[1].unwrap().label, "Shotgun");
        mark_supply(&mut cue, player, ("Weapon pod", [6., 0., 0.]));
        assert_eq!(cue.targets[1].unwrap().label, "Shotgun");
        cue.targets[1] = None;
        mark_supply(&mut cue, [5.1, 0., 0.], supply);
        mark_supply(&mut cue, player, ("Pelican", [f32::NAN, 0., 0.]));
        assert_eq!(cue.targets[1], None);
        mark_supply(&mut cue, player, ("Pelican", [0., 54., 31.]));
        assert_eq!(cue.targets[1].unwrap().label, "Pelican");
        cue.targets[1] = None;
        cue.capture = Some(0.25);
        mark_supply(&mut cue, player, supply);
        assert_eq!(cue.targets[1], None);
    }

    #[test]
    fn crossing_tracks_the_vehicle_in_forward_and_reverse_on_both_banks() {
        for side in [-1., 1.] {
            for x in [224., 480., 736., 992.] {
                let at = [x + 112., side * 224., -0.092];
                let out = crossing(x, side, at, [1.5, side * 13., 0.]).unwrap();
                let back = crossing(x, side, at, [-0.5, -side * 4., 0.]).unwrap();
                assert_eq!(out.at, [x + 128., side * 352., SHOAL_Z]);
                assert_eq!(back.at, [x + 96., side * 96., SHOAL_Z]);
                for v in [[0.; 3], [4., 1., 0.], [0., -0.0055, 0.]] {
                    assert!(crossing(x, side, at, v).is_none());
                }
                for p in [out.at, back.at, [x + 160., at[1], 0.], [at[0], at[1], 4.]] {
                    assert!(crossing(x, side, p, [0., side * 4., 0.]).is_none());
                }
                assert!(crossing(x, -side, at, [0., 4., 0.]).is_none());
            }
        }
    }

    #[test]
    fn crossing_guides_the_remounted_driver_home_from_either_saddle() {
        for side in [-1., 1.] {
            // Parked position from the recovery trial. The drive samples
            // come from the separate reverse run across the shoal.
            let parked = [351.987, side * 386.219, 2.533];
            let home = [0.12, -side * 4., 0.];
            let cue =
                crate::objective_hud::incursion("Optional", None, ("Relic", [0.; 3]), None, None);
            let mut expected = cue;
            expected.targets[1] = crossing(224., side, parked, home);
            assert_eq!(
                expected.targets[1].unwrap().at,
                [352., side * 352., SHOAL_Z]
            );
            for at in [
                parked,
                [352.147, side * 373.683, 2.462],
                [352.184, side * 365.676, 1.494],
                [352.186, side * 357.351, 0.243],
            ] {
                assert_eq!(
                    guidance(crossing(224., side, at, home), || None, || cue),
                    expected
                );
                for v in [[0.; 3], [0., side * 6., 0.], [3., -side, 0.]] {
                    assert!(crossing(224., side, at, v).is_none());
                }
            }
            for at in [
                [359., parked[1], 2.5],
                [355., side * 390., 2.5],
                [352., side * (SADDLE_END + 1.), 2.5],
                [352., parked[1], 11.4],
            ] {
                assert!(crossing(224., side, at, home).is_none());
            }
        }
    }

    #[test]
    fn crossing_skid_preserves_a_recent_return_but_cannot_extend_it() {
        for side in [-1., 1.] {
            let at = [352.48, side * 368.03, 1.86];
            let mut last = None;
            let mut drive = |tick, x, v| {
                steer(224., side, at, [x, side * v, 0.], tick, &mut last).map(|t| t.label)
            };
            assert_eq!(drive(30, 3., -1.), None);
            assert_eq!(drive(31, 0., -5.), Some("Shoal crossing"));
            assert_eq!(drive(55, 3., -1.), Some("Shoal crossing"));
            assert_eq!(drive(56, 3., -1.), None);
            assert_eq!(drive(57, 0., -5.), Some("Shoal crossing"));
            assert_eq!(drive(58, 0., 0.), None);
            assert_eq!(drive(59, 3., -1.), None);
            assert_eq!(drive(60, 0., -5.), Some("Shoal crossing"));
            assert_eq!(drive(61, 0., 5.), None);
            assert_eq!(drive(62, 3., -1.), None);
        }
    }

    #[test]
    fn crossing_home_releases_the_loose_rifle_cue_on_both_banks() {
        for side in [-1., 1.] {
            // Recorded departure after remounting at the island saddle.
            let at = [351.851, side * 383.924, 2.533];
            let path = agent_proto::hot::lookout_path(224., side);
            let lookout = || route_cue(at, &path, Some((path[12], LOOKOUT[0])));
            let mainland = || {
                crate::objective_hud::incursion(
                    "Optional - Take the relic",
                    Some(at),
                    ("Relic", [402., side * 56., 4.]),
                    None,
                    None,
                )
            };
            for v in [[0.; 3], [0., side * 5., 0.], [3., -side, 0.]] {
                let cue = guidance(crossing(224., side, at, v), lookout, mainland);
                assert_eq!(cue.text, "Lookout cache");
                assert_eq!(cue.targets[0].unwrap().label, "Lookout ramp");
                assert!(cue.targets[1].is_none());
            }
            let home = crossing(224., side, at, [-0.5, -side * 5., 0.]);
            let cue = guidance(home, || panic!("driver already heading home"), mainland);
            assert_eq!(cue.text, "Optional - Take the relic");
            assert_eq!(cue.targets[0], mainland().targets[0]);
            assert_eq!(cue.targets[1].unwrap().label, "Shoal crossing");
        }
    }

    #[test]
    fn crossing_return_clears_the_reef_before_aiming_for_the_mainland() {
        for side in [-1., 1.] {
            let target =
                |x, v, z| crossing(480., side, [x, side * v, z], [0.5, -side * 5., 0.]).unwrap();
            for (x, v, z) in [
                (605.5, 373., 2.44),    // west end of the turnaround
                (603.02, 373.05, 2.42), // wider driven turn
                (605.5, 354., 0.),      // near the join, still off line
                (612., 353., 0.),
            ] {
                let cue = target(x, v, z);
                assert_eq!(cue.label, "Shoal crossing");
                assert_eq!(cue.at, [608., side * 352., SHOAL_Z]);
            }
            for (x, v) in [(608., 355.), (608., 352.), (604., 351.), (600., 333.)] {
                let cue = target(x, v, SHOAL_Z);
                assert_eq!(cue.label, "Mainland beach");
                assert_eq!(cue.at, [576., side * 96., SHOAL_Z]);
            }
        }
    }

    #[test]
    fn crossing_only_reads_a_live_drivers_vehicle() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x10000, 8);
        m.put_u32(global::OBJECTS.base, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        let car = objects::Body::at(0x30000);
        let rider = objects::Body::at(0x40000);
        m.map(car.addr, 0x1000);
        m.map(rider.addr, 0x1000);
        header.set_body(&mut m, car.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        car.set_parent(&mut m, None).unwrap();
        let v = [0., -5., 0.];
        Object::at(car.addr)
            .set(&mut m, Object::VELOCITY, v)
            .unwrap();
        rider.set_parent(&mut m, Some(id)).unwrap();
        let unit = Unit::at(rider.addr);
        unit.set(&mut m, Unit::SEAT, 1).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
        unit.set(&mut m, Unit::SEAT, 0).unwrap();
        assert_eq!(driver_velocity(&m, rider), Some(v));
        rider.set_parent(&mut m, None).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
        rider.set_parent(&mut m, Some(id)).unwrap();
        let home = driver_velocity(&m, rider)
            .and_then(|v| crossing(224., 1., [351.987, 386.219, 2.533], v));
        assert_eq!(home.unwrap().label, "Shoal crossing");
        car.set_damage_flags(&mut m, DEPLETED).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
    }

    #[test]
    fn crossing_leaves_challenges_and_existing_markers_alone() {
        let target = crossing(480., 1., [592., 224., 0.], [0., 5., 0.]);
        let mut cue =
            crate::objective_hud::incursion("Optional", None, ("Deck", [0.; 3]), None, None);
        cue.merit = Some(3);
        let mut expected = cue;
        expected.targets[1] = target;
        assert_eq!(guidance(target, || None, || cue), expected);
        let home = crossing(480., 1., [608., 381., 2.5], [0., -5., 0.]);
        assert_eq!(guidance(home, || None, || expected), expected);
        cue.capture = Some(0.4);
        assert_eq!(guidance(home, || None, || cue), cue);
    }
}
