//! A passing column on the same road the player can drive. The route
//! steers horizontal velocity only. Havok owns elevation, contacts and
//! roll. The rider keeps native perception and can be killed or evicted.
use super::*;
use crate::firefight::{guest, ship};
use guest_layout::{DatumHandle, Object, Unit, entry::GuestCall, object::DEPLETED, points};

mod cargo;

const GHOST: &str = r"objects\vehicles\ghost\ghost";
const SHADOW: &str = r"objects\vehicles\creep\creep";
const CRUISE: f32 = 6.5;
// The packed Grunt graph includes creep_d and ghost_d. The shared
// multiplayer Elite graph can drive the escort but lacks creep_d.
const LEAD: usize = 4;
const LEAD_START: usize = 4;
const COLUMN: [(usize, usize); 3] = [(LEAD, LEAD_START), (8, 2), (9, 0)];

// Keep the initial spacing at the far end of the drive. A parked rider
// leaves the steering loop, so following its live position alone would
// send both escorts to the same point as the carrier.
fn arrival(road: &[Point], start: usize) -> usize {
    road.len() - 1 - (LEAD_START - start)
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Traffic {
    #[serde(skip)]
    drive: Arc<[Point]>,
    vehicles: Vec<Rider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport_error: Option<String>,
    pub(super) error: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
struct Rider {
    post: usize,
    unit: u32,
    vehicle: u32,
    tag: u32,
    vehicle_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cargo: Option<cargo::Payload>,
    position: Point,
    waypoint: usize,
    #[serde(skip)]
    destination: usize,
    phase: &'static str,
}

impl Traffic {
    pub fn new(road: &[Point]) -> Self {
        Self {
            drive: road.into(),
            ..Self::default()
        }
    }
}

fn along(from: Point, to: Point, speed: f32) -> Point {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let scale = speed / dx.hypot(dy).max(0.01);
    [dx * scale, dy * scale, 0.]
}

impl Rider {
    // Same linear-only call as the vehicle solver's pull. b7740 alone
    // changes the object's copy, which the next Havok pose overwrites.
    // b77d0 also updates the component and wakes the rigid body.
    fn drive(self, linear: u32) -> GuestCall {
        GuestCall::new(sim_objects::vehicle_physics::solve::addr::IMPULSE)
            .esi(self.vehicle)
            .eax(0)
            .args([linear])
    }

    fn body(self, m: &dyn GuestMemory) -> Option<Object> {
        let (objects::BIPED, driver) = objects::get(m, DatumHandle(self.unit)).ok()?? else {
            return None;
        };
        let (objects::VEHICLE, vehicle) = objects::get(m, DatumHandle(self.vehicle)).ok()?? else {
            return None;
        };
        let unit = Unit::at(driver.addr);
        (driver.parent(m).ok()? == Some(DatumHandle(self.vehicle))
            && unit.player(m).ok()?.is_none()
            && unit.seat(m).ok()? == 0
            && vehicle.definition(m).ok()? == Some(DatumHandle(self.tag))
            && vehicle.parent(m).ok()?.is_none()
            && ship::free_seats(m, self.vehicle, 2) == Some(1)
            && self.cargo.is_none_or(|load| load.safe(m, self.vehicle))
            && (driver.damage_flags(m).ok()? | vehicle.damage_flags(m).ok()?) & DEPLETED == 0)
            .then(|| Object::at(vehicle.addr))
    }

    fn steer(
        &mut self,
        road: &[Point],
        leader: Option<Point>,
        player: Option<Point>,
    ) -> Option<Point> {
        let at = self.position;
        // Never skip an unvisited bend or pull a displaced vehicle back.
        let mut next = *road.get(self.waypoint)?;
        while (at[0] - next[0]).hypot(at[1] - next[1]) < 2.4 {
            if self.waypoint == self.destination {
                self.phase = "arrived";
                return Some([0.; 3]);
            }
            self.waypoint += 1;
            next = road[self.waypoint];
        }
        if !(distance2(at, next) < 14. * 14.) {
            self.phase = "diverted";
            return None;
        }
        let cruise = if self.vehicle_type == "shadow" {
            4.5
        } else {
            CRUISE
        };
        let speed = leader.map_or(cruise, |p| ((at[0] - p[0] - 3.) * 1.6).clamp(0., cruise));
        let gap = if self.vehicle_type == "shadow" {
            8.
        } else {
            6.
        };
        let yield_to_player = player.is_some_and(|p| p[0] < at[0] && distance2(p, at) < gap * gap);
        self.phase = if yield_to_player || speed == 0. {
            "yielding"
        } else {
            "moving"
        };
        Some(along(at, next, if yield_to_player { 0. } else { speed }))
    }

    fn active(self) -> bool {
        matches!(self.phase, "moving" | "yielding")
    }
}

impl Job {
    // Use existing transit actors only. A refused seat leaves that actor
    // on its foot order. The kit's actor and kill budgets never grow.
    pub(super) async fn launch_convoy(&self, cx: &Cx, scratch: u32) {
        let drive = self.roster().convoy.drive.clone();
        if drive.is_empty() {
            return;
        }
        if drive.len() < 6 {
            self.roster().convoy.error = Some("convoy road has no lead waypoint".into());
            return;
        }
        let Some(tag) = sim_bridge::tag_names::datum_of(GHOST, *b"vehi") else {
            self.roster().convoy.error = Some("missing Ghost tag".into());
            return;
        };
        // A missing graph or transport leaves three Ghost starts on the same road.
        let carrier = sim_bridge::tag_names::datum_of(SHADOW, *b"vehi").and_then(|shadow| {
            let result = cx.read(|m| {
                self.authorize(m, true)?;
                let unit = self
                    .roster()
                    .members
                    .get(LEAD)
                    .ok_or("missing transit driver")?
                    .unit;
                cargo::kit(m, shadow, unit)
            });
            match result {
                Ok(kit) => Some(kit),
                Err(e) => {
                    self.roster().convoy.transport_error = Some(e);
                    None
                }
            }
        });
        if let Some(kit) = carrier {
            match self
                .mount(cx, scratch, kit.tag, LEAD, LEAD_START, &drive, "shadow")
                .await
            {
                Ok(rider) => {
                    if let Err(e) = self.load_ghost(cx, scratch, rider, kit, tag, &drive).await {
                        self.roster().convoy.transport_error = Some(e);
                    }
                }
                Err(e) => self.roster().convoy.transport_error = Some(e),
            }
        }
        for (post, start) in COLUMN {
            if post == LEAD && carrier.is_some() {
                continue;
            }
            if let Err(e) = self
                .mount(cx, scratch, tag, post, start, &drive, "ghost")
                .await
            {
                self.roster().convoy.error = Some(e);
            }
        }
    }

    async fn mount(
        &self,
        cx: &Cx,
        scratch: u32,
        tag: u32,
        post: usize,
        start: usize,
        road: &[Point],
        vehicle_type: &'static str,
    ) -> Result<Rider, String> {
        let [x, y, z] = road[start];
        let floor = guest::ground(cx, scratch, [x, y], z + 2., z - 2.)
            .await
            .map_err(|e| e.to_string())?
            .filter(|f| (*f - z).abs() < 1.25)
            .ok_or("convoy start unsupported")?;
        let at = [x, y, floor + 0.45];
        let unit = cx.read(|m| -> Result<_, String> {
            self.authorize(m, true)?;
            self.sample(m)?;
            let roster = self.roster();
            let rider = roster.members.get(post).ok_or("missing transit actor")?;
            if !in_transit(self.defenders, post)
                || !rider.alive
                || rider.rider_squad.is_some()
                || !body(m, None).is_some_and(|p| {
                    distance2(at, p.at) > 18. * 18. && distance2(rider.position, p.at) > 9. * 9.
                })
            {
                return Err("convoy start occupied or visible at close range".into());
            }
            if vehicle_type == "shadow" {
                cargo::clear(m, [x, y, floor], road[start + 1])?;
            } else {
                for dx in [-0.85, 0., 0.85] {
                    clearance(m, [x + dx, y, floor], false, 2., None)?;
                }
            }
            Ok(rider.unit)
        })?;
        let axes = (along(at, road[start + 1], 1.), [0., 0., 1.]);
        let vehicle = calls::spawn(cx, scratch, tag, at, Some(axes))
            .await
            .map_err(|e| format!("convoy creation: {e:?}"))?
            .map_err(|e| e.message)?;
        let mut rider = Rider {
            post,
            unit,
            vehicle,
            tag,
            vehicle_type,
            cargo: None,
            position: at,
            waypoint: start + 1,
            destination: arrival(road, start),
            phase: "unseated",
        };
        self.roster().convoy.vehicles.push(rider);
        let label = cx.read(|m| {
            self.authorize(m, true)?;
            let (objects::BIPED, driver) = objects::get(m, DatumHandle(unit))
                .map_err(|e| format!("convoy driver: {e:?}"))?
                .ok_or("missing convoy driver")?
            else {
                return Err("invalid convoy driver".to_string());
            };
            if driver.parent(m).ok() != Some(None)
                || !Unit::at(driver.addr).player(m).is_ok_and(|d| d.is_none())
                || !flyover::owned(m, vehicle, tag).map_err(|e| e.message)?
            {
                return Err("convoy driver or vehicle already occupied".into());
            }
            objects::first_seat_label(m, vehicle).ok_or_else(|| "missing convoy driver seat".into())
        })?;
        cx.call(
            GuestCall::new(points::UNIT_ENTER_VEHICLE.base)
                .ebx(vehicle)
                .args([unit, label]),
        )
        .await
        .map_err(|e| format!("convoy seat: {e:?}"))?;
        if cx.read(|m| rider.body(m).is_none()) {
            self.remove_empty(cx, rider).await?;
            return Err(format!("transit actor {post} refused the driver seat"));
        }
        rider.phase = "moving";
        let mut r = self.roster();
        r.members[post].driver_of = Some(vehicle);
        *r.convoy.vehicles.last_mut().unwrap() = rider;
        Ok(rider)
    }

    async fn remove_empty(&self, cx: &Cx, rider: Rider) -> Result<(), String> {
        let empty = cx.read(|m| {
            self.authorize(m, false)?;
            Ok::<_, String>(
                rider.cargo.is_none_or(|load| load.safe(m, rider.vehicle))
                    && flyover::owned(m, rider.vehicle, rider.tag).map_err(|e| e.message)?,
            )
        })?;
        if empty {
            cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([rider.vehicle]))
                .await
                .map_err(|e| format!("convoy cleanup: {e:?}"))?;
        }
        Ok(())
    }
    pub(super) async fn erase_convoy(&self, cx: &Cx) -> Result<(), String> {
        let vehicles = self.roster().convoy.vehicles.clone();
        for r in vehicles {
            self.remove_empty(cx, r).await?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Control {
    pending: Option<PendingCall>,
    last: Option<u64>,
}

impl Control {
    pub fn drain(&mut self, job: &Job) -> bool {
        if let Some(ticket) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return false;
            };
            self.pending = None;
            if let Err(e) = answer {
                let mut r = job.roster();
                r.convoy.error = Some(e.message);
                for v in &mut r.convoy.vehicles {
                    if v.active() {
                        v.phase = "interrupted"
                    }
                }
            }
        }
        true
    }

    pub fn advance(&mut self, m: &dyn GuestMemory, job: &Job, calls: &Shared, tick: u64) {
        if !self.drain(job) || self.last.is_some_and(|last| tick.saturating_sub(last) < 3) {
            return;
        }
        let mut commands = Vec::new();
        {
            let mut r = job.roster();
            let traffic = &mut r.convoy;
            if traffic.vehicles.is_empty() {
                return;
            }
            self.last = Some(tick);
            let player = body(m, None).map(|p| p.at);
            let mut leader = None;
            for v in &mut traffic.vehicles {
                if let Some(load) = &mut v.cargo {
                    load.observe(m, v.vehicle);
                }
                if !v.active() {
                    continue;
                }
                let Some(pos) = v.body(m).and_then(|b| b.position(m).ok()) else {
                    v.phase = "released";
                    continue;
                };
                v.position = pos;
                if let Some(vel) = v.steer(&traffic.drive, leader, player) {
                    commands.push((*v, vel));
                    leader = Some(pos);
                }
            }
        }
        if commands.is_empty() {
            return;
        }
        let work = job.clone();
        let ticket = calls::submit_incursion(calls, move |cx, scratch| {
            let work = work.clone();
            let commands = commands.clone();
            async move {
                for (v, mut velocity) in commands {
                    let vertical = cx
                        .read(|m| {
                            work.authorize(m, true)?;
                            Ok::<_, String>(
                                v.body(m).and_then(|o| o.velocity(m).ok()).map(|vel| vel[2]),
                            )
                        })
                        .map_err(unavailable)?;
                    let Some(vz) = vertical.filter(|z| z.is_finite()) else {
                        continue;
                    };
                    velocity[2] = vz;
                    cx.write(|m| {
                        velocity
                            .iter()
                            .enumerate()
                            .try_for_each(|(i, v)| m.set_f32(scratch + 4 * i as u32, *v))
                    })
                    .map_err(|e| unavailable(format!("convoy vector: {e:?}")))?;
                    cx.call(v.drive(scratch))
                        .await
                        .map_err(|e| unavailable(format!("convoy drive: {e:?}")))?;
                }
                Ok(Value::Null)
            }
        });
        match ticket {
            Ok(t) => self.pending = Some(t),
            Err(e) => job.roster().convoy.error = Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rider() -> Rider {
        Rider {
            post: 8,
            unit: 100,
            vehicle: 101,
            tag: 102,
            vehicle_type: "ghost",
            cargo: None,
            position: [12., 0., 4.],
            waypoint: 1,
            destination: ROAD.len() - 1,
            phase: "moving",
        }
    }
    const ROAD: [Point; 4] = [[12., 0., 4.], [8., 0., 4.], [4., 2., 4.], [0., 2., 4.]];
    #[test]
    fn convoy_drives_the_physics_component_and_keeps_angular_motion() {
        assert_eq!(
            rider().drive(0x9000),
            GuestCall::new(0x000b_77d0).esi(101).eax(0).args([0x9000])
        );
    }

    #[test]
    fn shadow_slows_the_column_and_yields_earlier_than_the_escorts() {
        let mut lead = Rider {
            vehicle_type: "shadow",
            ..rider()
        };
        let player = Some([5., 0., 4.]);
        assert_eq!(lead.steer(&ROAD, None, player), Some([0.; 3]));
        assert_eq!(rider().steer(&ROAD, None, player), Some([-CRUISE, 0., 0.]));
        assert_eq!(lead.steer(&ROAD, None, None), Some([-4.5, 0., 0.]));
        assert_eq!(
            rider().steer(&ROAD, Some([9., 0., 4.]), None),
            Some([0.; 3])
        );
    }

    #[test]
    fn convoy_yields_to_traffic_then_follows_the_bend() {
        let mut r = rider();
        assert_eq!(r.steer(&ROAD, Some([10., 0., 4.]), None), Some([0.; 3]));
        assert_eq!(r.steer(&ROAD, None, Some([9., 0., 4.])), Some([0.; 3]));
        assert_eq!(r.phase, "yielding");
        assert_eq!(
            r.steer(&ROAD, None, Some([16., 0., 4.])),
            Some([-CRUISE, 0., 0.])
        );
        r.position = ROAD[1];
        let [x, y, z] = r.steer(&ROAD, None, None).unwrap();
        assert!(x < 0. && y > 0. && z == 0.);
        assert_eq!(r.waypoint, 2);
        r.position = ROAD[2];
        r.steer(&ROAD, None, None);
        r.position = ROAD[3];
        assert_eq!(r.steer(&ROAD, None, None), Some([0.; 3]));
        assert_eq!(r.phase, "arrived");
        assert!(!r.active());
    }
    #[test]
    fn escorts_park_behind_the_lead_even_after_its_steering_stops() {
        let road: [Point; 29] = std::array::from_fn(|i| [184. - i as f32 * 4., 0., 4.]);
        let mut stops = vec![];
        for (post, start) in COLUMN {
            let mut r = Rider {
                post,
                position: road[start],
                waypoint: start + 1,
                destination: arrival(&road, start),
                ..rider()
            };
            for &at in &road[start + 1..] {
                r.position = at;
                let speed = r.steer(&road, None, None).unwrap();
                if !r.active() {
                    assert_eq!(speed, [0.; 3]);
                    assert_eq!(r.phase, "arrived");
                    stops.push(at[0]);
                    break;
                }
                assert!(speed[0] < 0.);
            }
        }
        assert_eq!(stops, [72., 80., 88.]);
    }

    #[test]
    fn convoy_relinquishes_a_displaced_vehicle() {
        let mut r = rider();
        r.position[1] = 20.;
        assert!(r.steer(&ROAD, None, None).is_none());
        assert_eq!(r.phase, "diverted");
        assert!(!r.active());
    }
}
