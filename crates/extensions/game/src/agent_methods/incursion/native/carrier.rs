//! A capital ship replaces one pressure transport. The hull and the two
//! slipspace pulses are scenery. Only the ordinary reserve owns passengers.
use super::*;
use guest_layout::{
    DatumHandle, Object, entry::GuestCall, object::ObjectType, tags::GroupTag, view::Tags,
};

const SHIP: &str = r"scenarios\objects\covenant\military\capital_ship\capital_ship";
const OPEN: &str = r"effects\cinematics\05\slipspace_open";
// Local lift marker plus the root-node translation. The ship faces west.
const EMITTER: Point = [-15.005 + 1.772, 0., -11.578 + 3.349];
const PULSE: u64 = 226; // Both events of the non-looping 05 effect.
const CROSS: u64 = 36;
const DEADLINE: u64 = 540;

fn tag(path: &str) -> Option<u32> {
    sim_bridge::tag_names::datum_of(path, *b"scen")
}

// The visual beam reaches the ramp. The supplied scenery has no collision.
// Never exempt a vehicle, or any other scenery with a similarly large bound.
pub(super) fn visual(m: &dyn GuestMemory, id: u32) -> bool {
    let Some((kind, body)) = objects::get(m, DatumHandle(id)).ok().flatten() else {
        return false;
    };
    if kind != ObjectType::Scenery as u8 {
        return false;
    }
    let Some(def) = body.definition(m).ok().flatten() else {
        return false;
    };
    [SHIP, OPEN].iter().any(|name| tag(name) == Some(def.raw()))
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Piece {
    object: u32,
    tag: u32,
    ship: bool,
    position: Point,
    #[serde(skip_serializing_if = "Option::is_none")]
    lift_control: Option<bool>,
}

impl Piece {
    fn owned(self, m: &dyn GuestMemory) -> Result<bool, String> {
        if !pickups::loose_object(m, self.object, self.tag, ObjectType::Scenery as u8)? {
            return Ok(false);
        }
        let (_, body) = objects::get(m, DatumHandle(self.object))
            .map_err(|e| format!("carrier scenery: {e:?}"))?
            .ok_or("lost carrier scenery")?;
        Ok(Object::at(body.addr)
            .first_child(m)
            .map_err(|e| format!("carrier child: {e:?}"))?
            .is_none())
    }

    pub(super) fn check(self, m: &dyn GuestMemory) -> Result<(), String> {
        if self.ship
            && self.owned(m)?
            && objects::get(m, DatumHandle(self.object))
                .ok()
                .flatten()
                .and_then(|(_, b)| b.position(m).ok())
                .is_some_and(|p| distance2(p, self.position) < 1.)
        {
            Ok(())
        } else {
            Err("carrier no longer on station".into())
        }
    }

    pub(super) fn release_height(self, m: &dyn GuestMemory, floor: f32) -> Result<f32, String> {
        self.check(m)?;
        let z = self.position[2] + EMITTER[2] - 3.;
        (3.0..=160.)
            .contains(&(z - floor))
            .then_some(z)
            .ok_or_else(|| "unsafe carrier release".into())
    }
}

// Root remains in the starter play volume (z < 160). The beam's lower end,
// local z -148.66 plus root +3.349, just penetrates the sloping walk.
fn pose([x, y, z]: Point) -> Point {
    [x + EMITTER[0], y, z + 143.]
}

impl Job {
    async fn emit(&self, cx: &Cx, scratch: u32, mut at: Point, ship: bool) -> Result<(), String> {
        let tag = tag(if ship { SHIP } else { OPEN }).ok_or("carrier tag unavailable")?;
        cx.read(|m| -> Result<(), String> {
            self.authorize(m, true)?;
            runtime::active(m)?;
            if !matches!(Tags.get(m, DatumHandle(tag), GroupTag::from_chars(*b"scen")), Ok(Some(addr)) if addr != 0) {
                return Err("carrier scenery unavailable".into());
            }
            Ok(())
        })?;
        if !ship {
            // Centre of the ship's bounding sphere, in its west-facing frame.
            at[0] += 47.5;
        }
        let object = calls::spawn(cx, scratch, tag, at, Some(([-1., 0., 0.], [0., 0., 1.])))
            .await
            .map_err(|e| format!("carrier spawn: {e:?}"))?
            .map_err(|e| e.message)?;
        // Record inside the guest job, even if Stop overtakes its answer.
        let piece = Piece {
            object,
            tag,
            ship,
            position: at,
            lift_control: None,
        };
        self.roster().reserve.carrier.push(piece);
        if ship {
            // Both transparent lift materials read this script input. Keep
            // the reserve moving even if a map lacks the optional effect.
            let enabled = cx.write(|m| -> Result<bool, String> {
                self.authorize(m, true)?;
                piece.check(m)?;
                let Some(name) = sim_bridge::step_structure::string_id(m, "grav_lift_control").flatten() else {
                    return Ok(false);
                };
                engine::hs_runtime::try_set_object_function(m, DatumHandle(object), name, 1.)
                    .map_err(|e| format!("carrier lift control: {e:?}"))
            })?;
            if let Some(hull) = self.roster().reserve.carrier.iter_mut().find(|p| p.object == object) {
                hull.lift_control = Some(enabled);
            }
        }
        Ok(())
    }

    async fn clear_carrier(&self, cx: &Cx, hull_only: bool) -> Result<(), String> {
        let pieces = self.roster().reserve.carrier.clone();
        for piece in pieces.into_iter().filter(|p| !hull_only || p.ship) {
            let check = |m: &dyn GuestMemory| {
                self.authorize(m, false)?;
                piece.owned(m)
            };
            if cx.read(check)? {
                cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([piece.object]))
                    .await
                    .map_err(|e| format!("carrier cleanup: {e:?}"))?;
                if cx.read(check)? {
                    return Err("carrier still present".into());
                }
            }
        }
        Ok(())
    }

    pub(super) async fn erase_carrier(&self, cx: &Cx) -> Result<(), String> {
        self.clear_carrier(cx, false).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Ready,
    Opening,
    Overhead,
    Closing,
    Afterglow,
    Gone,
    CleanupFailed,
}

impl Stage {
    fn next(self, elapsed: u64, launch: bool, active: bool, delivered: bool) -> Option<Self> {
        use Stage::*;
        match self {
            Ready if launch && active => Some(Opening),
            Opening if !active => Some(Gone),
            Opening if elapsed >= CROSS => Some(Overhead),
            Overhead
                if !active || elapsed >= DEADLINE || (delivered && elapsed >= PULSE - CROSS) =>
            {
                Some(Closing)
            }
            Closing if elapsed >= CROSS => Some(Afterglow),
            Afterglow if elapsed >= PULSE - CROSS => Some(Gone),
            _ => None,
        }
    }
}

pub(super) struct Pass {
    stage: Stage,
    at: Option<Point>,
    since: u64,
    pending: Option<(Stage, PendingCall)>,
    error: Option<String>,
}

impl Pass {
    pub(super) fn new(requested: bool) -> Option<Self> {
        (requested && tag(SHIP).is_some() && tag(OPEN).is_some()).then_some(Self {
            stage: Stage::Ready,
            at: None,
            since: 0,
            pending: None,
            error: None,
        })
    }

    pub(super) fn view(&self, pieces: &[Piece]) -> Value {
        json!({"phase":self.stage, "since":self.since, "position":self.at,
            "beam":self.at.map(|p| [p[0]-EMITTER[0],p[1],p[2]+EMITTER[2]]),
            "pieces":pieces,"pending":self.pending.as_ref().map(|p|p.0),"error":self.error})
    }

    pub(super) fn drain(&mut self, tick: u64) -> bool {
        if let Some((stage, ticket)) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return false;
            };
            if let Err(e) = answer {
                self.error = Some(e.message);
                if *stage == Stage::Gone {
                    // Visit retirement makes the next attempt under its
                    // own authorization. Never retry a bad read every tick.
                    self.stage = Stage::CleanupFailed;
                }
            } else {
                self.stage = *stage;
                self.since = tick;
            }
            self.pending = None;
        }
        true
    }

    pub(super) fn advance(
        &mut self,
        job: &Job,
        calls: &Shared,
        tick: u64,
        launch: Option<Point>,
        active: bool,
        delivered: bool,
    ) -> Option<Piece> {
        if !self.drain(tick) {
            return None;
        }
        let next = if self.error.is_some() {
            if matches!(self.stage, Stage::Gone | Stage::CleanupFailed) {
                return None;
            }
            Stage::Gone
        } else if let Some(next) = self.stage.next(
            tick.saturating_sub(self.since),
            launch.is_some(),
            active,
            delivered,
        ) {
            next
        } else {
            return (self.stage == Stage::Overhead)
                .then(|| {
                    job.roster()
                        .reserve
                        .carrier
                        .iter()
                        .find(|p| p.ship)
                        .copied()
                })
                .flatten();
        };
        if let Some(at) = launch {
            self.at = Some(pose(at));
        }
        let at = self.at?;
        let job = job.clone();
        match calls::submit_incursion(calls, move |cx, scratch| {
            let job = job.clone();
            async move {
                match next {
                    Stage::Opening | Stage::Closing => job.emit(&cx, scratch, at, false).await,
                    Stage::Overhead => job.emit(&cx, scratch, at, true).await,
                    Stage::Afterglow => job.clear_carrier(&cx, true).await,
                    Stage::Gone => job.erase_carrier(&cx).await,
                    Stage::Ready | Stage::CleanupFailed => unreachable!(),
                }
                .map(|_| Value::Null)
                .map_err(unavailable)
            }
        }) {
            Ok(ticket) => self.pending = Some((next, ticket)),
            Err(e) => self.error = Some(e),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn west_facing_lift_reaches_the_ramp_and_stays_inside_the_play_volume() {
        for site in 0..4 {
            for y in [-56., 56.] {
                let x = 224. + site as f32 * 256. + 150.;
                let ground = [x, y, 7.5];
                let p = pose(ground);
                assert!((p[0] - EMITTER[0] - x).abs() < 0.001 && p[1] == y);
                assert!(p[2] < 160. && p[2] - 148.66 + 3.349 < ground[2]);
                assert!((3.0..160.).contains(&(p[2] + EMITTER[2] - 3. - ground[2])));
            }
        }
    }

    #[test]
    fn one_pair_per_pass_with_time_for_both_pulses_and_a_blocked_lane_timeout() {
        use Stage::*;
        assert_eq!(Ready.next(0, true, true, false), Some(Opening));
        assert_eq!(Opening.next(CROSS - 1, true, true, false), None);
        assert_eq!(Opening.next(CROSS, true, true, false), Some(Overhead));
        assert_eq!(Opening.next(0, false, false, false), Some(Gone));
        assert_eq!(Overhead.next(PULSE - CROSS - 1, false, true, true), None);
        assert_eq!(
            Overhead.next(PULSE - CROSS, false, true, true),
            Some(Closing)
        );
        assert_eq!(Overhead.next(DEADLINE - 1, false, true, false), None);
        assert_eq!(Overhead.next(DEADLINE, false, true, false), Some(Closing));
        assert_eq!(Closing.next(CROSS, false, false, true), Some(Afterglow));
        assert_eq!(
            Afterglow.next(PULSE - CROSS, false, false, true),
            Some(Gone)
        );
        assert_eq!(Gone.next(1000, true, true, false), None);
    }

    #[test]
    fn scenery_cleanup_refuses_vehicles_attachments_and_reused_slots() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x1_0000, 1);
        m.put_u32(global::OBJECTS.base, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        let body = objects::Body::at(0x2_0000);
        m.map(body.addr, 0x400);
        header.set_body(&mut m, body.addr).unwrap();
        header.set_kind(&mut m, ObjectType::Scenery as u8).unwrap();
        let piece = Piece {
            object: id.raw(),
            tag: 0x9000_0001,
            ship: true,
            position: [0.; 3],
            lift_control: None,
        };
        body.set_definition(&mut m, Some(DatumHandle(piece.tag)))
            .unwrap();
        body.set_parent(&mut m, None).unwrap();
        let child = body.addr + Object::FIRST_CHILD.offset;
        m.put_u32(child, u32::MAX);
        assert!(piece.owned(&m).unwrap());
        assert!(
            !Piece {
                object: piece.object ^ (1 << 16),
                ..piece
            }
            .owned(&m)
            .unwrap()
        );
        m.put_u32(child, 0x1_0002);
        assert!(!piece.owned(&m).unwrap());
        m.put_u32(child, u32::MAX);
        body.set_parent(&mut m, Some(DatumHandle(0x1_0003)))
            .unwrap();
        assert!(!piece.owned(&m).unwrap());
        body.set_parent(&mut m, None).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        assert!(!piece.owned(&m).unwrap());
    }
}
