//! A transport or carrier lift guides one newly placed biped at a time per column.
//! The kit needs a ground start. Put it below the hull in that same guest
//! job, before the next simulation step. Never disable AI or gravity.
use super::*;
use crate::rules::world::objects::{Place, put};
use guest_layout::{DatumHandle, ObjectHeader, object::header::DELETE};

mod departure;

const RELEASE: f32 = 1.75;
const STEP: f32 = 0.65;

// Clear the full standing cylinder, including thin roofs between posts.
// The binding already swept the bottom 1.6 WU on the sloping walk.
fn blocks(planes: &[[f32; 4]], [x, y, z]: Point, top: f32) -> bool {
    !planes.is_empty()
        && planes.iter().all(|&[a, b, c, d]| {
            let end = if c >= 0. { z + 1. } else { top + 1.6 };
            a * x + b * y + c * end <= d + 0.55 * a.hypot(b)
        })
}

pub(super) fn column(
    m: &dyn GuestMemory,
    hulls: &[agent::hot::instances::Instance],
    at: Point,
    top: f32,
) -> bool {
    (3.0..=160.).contains(&(top - at[2]))
        && !hulls
            .iter()
            .flat_map(|i| &i.hulls)
            .any(|h| blocks(&h.planes, at, top))
        && clearance(m, at, false, top - at[2] + 1.6, None).is_ok()
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Lift {
    unit: u32,
    actor: u32,
    ground: Point,
    start: Point,
    target: Point,
    order: u16,
    phase: Phase,
    interruption: Option<Interruption>,
    departure: departure::Playback,
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
enum Interruption {
    Displaced { observed: Point },
    Blocked { observed: Point, object: u32 },
    Unavailable,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Descending,
    Released,
    Interrupted,
}

impl Lift {
    pub(super) fn active(&self) -> bool {
        self.phase == Phase::Descending
    }

    fn next(self, position: Point) -> Option<Point> {
        if !self.active() || !(distance2(position, self.target) < 0.75 * 0.75) {
            return None;
        }
        let [x, y, z] = self.ground;
        let next = (self.target[2] - STEP).max(z + RELEASE);
        (next < position[2]).then_some([x, y, next])
    }

    fn checked_step(&mut self, m: &dyn GuestMemory, at: Point) -> Result<Option<Point>, String> {
        let Some(next) = self.next(at) else {
            self.interruption = Some(Interruption::Displaced { observed: at });
            return Ok(None);
        };
        if let Some(object) = obstacle(m, next, false, at[2] - next[2] + 1.6, Some(self.unit))? {
            self.interruption = Some(Interruption::Blocked { observed: at, object });
            return Ok(None);
        }
        Ok(Some(next))
    }

    // Only the reciprocal actor/unit pair in our separate reserve bank
    // can ride. Never pull a passenger out of a vehicle or recover a
    // displaced actor after an impact.
    fn verify(self, m: &dyn GuestMemory, member: &Member) -> Result<Point, String> {
        let read = |e| format!("lift passenger: {e:?}");
        if self.actor != member.actor
            || self.unit != member.unit
            || !member.alive
            || member.role != "reinforcement"
            || member.rider_squad.is_some()
        {
            return Err("lift passenger changed".into());
        }
        let header = objects::array(m)
            .map_err(read)?
            .ok_or("missing object pool")?
            .get(m, DatumHandle(self.unit))
            .map_err(read)?
            .ok_or("missing passenger")?;
        let body = objects::Body::at(header.body(m).map_err(read)?);
        if body.addr == 0
            || header.kind(m).map_err(read)? != objects::BIPED
            || ObjectHeader::at(header.addr).flags(m).map_err(read)? & DELETE != 0
            || body.parent(m).map_err(read)?.is_some()
            || body.damage_flags(m).map_err(read)? & guest_layout::object::DEPLETED != 0
        {
            return Err("lift passenger unavailable".into());
        }
        body.position(m).map_err(read)
    }

    async fn move_to(&mut self, cx: &Cx, at: Point) -> Result<(), String> {
        flyover::zero_velocity(cx, self.unit)
            .await
            .map_err(|e| e.message)?;
        put(
            cx,
            Place {
                object: self.unit,
                at,
            },
        )
        .await
        .map_err(|e| e.to_string())?;
        flyover::stop_component(cx, self.unit)
            .await
            .map_err(|e| e.message)?;
        sim_objects::biped::step_host::forget_motion(self.unit);
        self.target = at;
        Ok(())
    }
}

impl Job {
    pub(super) async fn embark(
        &self,
        cx: &Cx,
        seat: reinforcement::Seat,
        ground: Point,
        height: f32,
        order: u16,
    ) -> Result<(), String> {
        let ordinal = seat.ordinal;
        let (mut lift, row) = cx.read(|m| -> Result<_, String> {
            self.authorize(m, true)?;
            runtime::active(m)?;
            let mut r = self.roster();
            sample_members(m, &mut r.reserve.members, self.intent, false)?;
            let member = r
                .reserve
                .members
                .get(ordinal)
                .ok_or("missing reserve passenger")?;
            let start = [ground[0], ground[1], height];
            let lift = Lift {
                unit: member.unit,
                actor: member.actor,
                ground,
                start,
                target: ground,
                order,
                phase: Phase::Descending,
                interruption: None,
                departure: departure::Playback::Unavailable,
            };
            if !(distance2(lift.verify(m, member)?, ground) <= 0.25)
                || !owned_slot(m, member.squad, &r.reserve.members)?
                || r.reserve.lifts.len() != ordinal
            {
                return Err("unverified lift passenger".into());
            }
            clearance(
                m,
                ground,
                false,
                height - ground[2] + 1.6,
                Some(member.unit),
            )?;
            Ok((lift, member.class_row))
        })?;
        if let Err(e) = lift.move_to(cx, lift.start).await {
            // Placement succeeded but the engine refused the airborne pose.
            // Keep the new actor fighting at its verified ground start.
            let squad = self.roster().reserve.members[ordinal].squad;
            runtime::set_order(cx, squad, order).await?;
            return Err(e);
        }
        // One departure clip on the reserve biped. Its animation manager remains
        // under unit control, including when a hit interrupts the animation.
        lift.departure = departure::start(cx, lift.unit, seat.phantom_seat(), row).await;
        self.roster().reserve.lifts.push(lift);
        Ok(())
    }

    async fn lower(&self, cx: &Cx, index: usize, lift: &mut Lift) -> Result<(), String> {
        let (squad, next) = cx.read(|m| -> Result<_, String> {
            self.authorize(m, true)?;
            runtime::active(m)?;
            let mut r = self.roster();
            sample_members(m, &mut r.reserve.members, self.intent, false)?;
            let member = &r.reserve.members[index];
            let at = lift.verify(m, member)?;
            lift.departure.observe(m, lift.unit);
            Ok((member.squad, lift.checked_step(m, at)))
        })?;
        let next = match next {
            Ok(next) => next,
            Err(e) => {
                runtime::set_order(cx, squad, lift.order).await?;
                return Err(e);
            }
        };
        if let Some(at) = next {
            if let Err(e) = lift.move_to(cx, at).await {
                runtime::set_order(cx, squad, lift.order).await?;
                return Err(e);
            }
            if at[2] > lift.ground[2] + RELEASE {
                return Ok(());
            }
        }
        // One-way handover, including a knockback or newly blocked path.
        // Natural motion continues even if the order itself is refused.
        lift.phase = if next.is_some() {
            Phase::Released
        } else {
            Phase::Interrupted
        };
        runtime::set_order(cx, squad, lift.order).await
    }

    async fn lower_all(&self, cx: &Cx) -> Result<(), String> {
        let lifts = self.roster().reserve.lifts.clone();
        let mut failure = None;
        for (i, mut lift) in lifts.into_iter().enumerate().filter(|(_, l)| l.active()) {
            if let Err(e) = self.lower(cx, i, &mut lift).await {
                lift.phase = Phase::Interrupted;
                lift.interruption.get_or_insert(Interruption::Unavailable);
                failure = Some(e);
            }
            self.roster().reserve.lifts[i] = lift;
        }
        failure.map_or(Ok(()), Err)
    }
}

#[derive(Default)]
pub(super) struct Controller {
    pending: Option<PendingCall>,
    pub error: Option<String>,
}

impl Controller {
    pub fn drain(&mut self) -> bool {
        if let Some(ticket) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return false;
            };
            if let Err(e) = answer {
                self.error = Some(e.message);
            }
            self.pending = None;
        }
        true
    }

    pub fn advance(&mut self, job: &Job, calls: &Shared) {
        if !self.drain() || !job.roster().reserve.lifts.iter().any(Lift::active) {
            return;
        }
        let job = job.clone();
        match calls::submit_incursion(calls, move |cx, _| {
            let job = job.clone();
            async move {
                job.lower_all(&cx)
                    .await
                    .map(|_| Value::Null)
                    .map_err(unavailable)
            }
        }) {
            Ok(ticket) => self.pending = Some(ticket),
            Err(e) => self.error = Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{
        entry::{EntryFuture, Regs, Ret, testing},
        global, points,
        testing::FakeGuest,
        view::fake,
    };

    pub(super) fn passenger() -> (FakeGuest, Member, Lift, objects::Body, objects::Header) {
        let mut m = FakeGuest::new();
        let units = fake::datums::<objects::Header>(&mut m, 0x2_0000, 4);
        m.put_u32(global::OBJECTS.base, units.array.addr);
        let (id, header) = fake::push(&mut m, &units);
        let body = objects::Body::at(0x3_0000);
        m.map(body.addr, 0x1000);
        header.set_body(&mut m, body.addr).unwrap();
        header.set_kind(&mut m, objects::BIPED).unwrap();
        body.set_parent(&mut m, None).unwrap();
        let start = [854., 48., 27.];
        body.set_position(&mut m, start).unwrap();
        body.set_forward(&mut m, [0., 1., 0.]).unwrap();
        body.set_up(&mut m, [0., 0., 1.]).unwrap();
        let member = Member {
            actor: 0x10001,
            unit: id.raw(),
            role: "reinforcement",
            slot: 14,
            squad: 14,
            rider_squad: None,
            driver_of: None,
            team: 1,
            class_row: 2,
            character: 2,
            opposed_to_player: true,
            position: start,
            alive: true,
        };
        let lift = Lift {
            unit: member.unit,
            actor: member.actor,
            ground: [854., 48., -2.25],
            start,
            target: start,
            order: 3,
            phase: Phase::Descending,
            interruption: None,
            departure: departure::Playback::Unavailable,
        };
        (m, member, lift, body, header)
    }

    #[test]
    fn descent_ends_above_the_walk_and_never_reacquires_the_actor() {
        let (_, _, mut lift, _, _) = passenger();
        let mut steps = 0;
        while lift.target[2] > lift.ground[2] + RELEASE {
            let at = lift.next(lift.target).unwrap();
            assert!(at[2] < lift.target[2] && at[2] >= lift.ground[2] + RELEASE);
            assert_eq!(at[..2], lift.ground[..2]);
            lift.target = at;
            steps += 1;
            assert!(steps < 90);
        }
        assert!(steps > 30);
        assert!(lift.next(lift.target).is_none());
        lift.target = lift.start;
        assert!(lift.next(lift.ground).is_none());
        for phase in [Phase::Interrupted, Phase::Released] {
            lift.phase = phase;
            assert!(lift.next(lift.start).is_none());
        }
    }

    #[test]
    fn carrier_descent_stays_guided_past_the_phantom_drop_distance() {
        let (_, _, mut lift, _, _) = passenger();
        lift.target[2] = lift.ground[2] + 131.77;
        let mut steps = 0;
        while lift.target[2] > lift.ground[2] + RELEASE {
            let mut observed = lift.target;
            observed[2] -= 0.00454; // One gravity step between placements.
            lift.target = lift.next(observed).expect("guided down to release");
            steps += 1;
            assert!(steps < 210);
        }
        assert_eq!(steps, 201);
        assert_eq!(lift.target[2], lift.ground[2] + RELEASE);
    }

    #[test]
    fn lift_only_moves_the_same_living_unattached_passenger() {
        let (mut m, mut member, lift, body, header) = passenger();
        assert_eq!(lift.verify(&m, &member).unwrap(), lift.start);
        member.actor ^= 1 << 16;
        assert!(lift.verify(&m, &member).is_err());
        member.actor = lift.actor;
        body.set_parent(&mut m, Some(DatumHandle(0x20001))).unwrap();
        assert!(lift.verify(&m, &member).is_err());
        body.set_parent(&mut m, None).unwrap();
        body.set_damage_flags(&mut m, guest_layout::object::DEPLETED)
            .unwrap();
        assert!(lift.verify(&m, &member).is_err());
        body.set_damage_flags(&mut m, 0).unwrap();
        m.put_u8(header.addr + ObjectHeader::FLAGS.offset, DELETE);
        assert!(lift.verify(&m, &member).is_err());
    }

    #[test]
    fn interrupted_descent_identifies_a_blocker_or_unexpected_motion() {
        let (mut m, member, mut lift, body, _) = passenger();
        assert!(lift.checked_step(&m, lift.start).unwrap().is_some());
        assert!(lift.interruption.is_none());
        // Put the existing biped in the path of a different passenger.
        let mut other = lift;
        other.unit += 1;
        for (i, p) in lift.start.into_iter().enumerate() {
            m.put_f32(body.addr + guest_layout::Object::BOUND_CENTER.offset + 4 * i as u32, p);
        }
        assert!(other.checked_step(&m, other.start).unwrap().is_none());
        let blocked = serde_json::to_value(other).unwrap();
        assert_eq!(blocked["interruption"]["reason"], "blocked");
        assert_eq!(blocked["interruption"]["object"], member.unit);
        let mut displaced = lift.start;
        displaced[0] += 2.;
        assert!(lift.checked_step(&m, displaced).unwrap().is_none());
        let stop = serde_json::to_value(lift).unwrap();
        assert_eq!(stop["interruption"]["reason"], "displaced");
        assert_eq!(stop["interruption"]["observed"][0], displaced[0]);
    }

    #[test]
    fn thin_roof_and_airborne_obstacle_block_an_otherwise_clear_post() {
        let (mut m, _, lift, body, _) = passenger();
        let roof = [
            [0., 0., 1., 12.01],
            [0., 0., -1., -12.],
            [1., 0., 0., 853.5],
        ];
        assert!(blocks(&roof, lift.ground, lift.start[2]));
        assert!(!blocks(&roof, lift.ground, 7.));
        assert!(!blocks(&roof, [855., 48., -2.25], lift.start[2]));
        let center = body.addr + guest_layout::Object::BOUND_CENTER.offset;
        for (i, p) in [854., 48., 8.].into_iter().enumerate() {
            m.put_f32(center + 4 * i as u32, p);
        }
        m.put_f32(body.addr + guest_layout::Object::BOUND_RADIUS.offset, 0.5);
        assert!(clear_post(&m, lift.ground).is_ok());
        assert!(!column(&m, &[], lift.ground, lift.start[2]));
        assert!(clearance(&m, lift.ground, false, 31., Some(lift.unit)).is_ok());
    }

    #[test]
    fn guest_step_clears_fall_speed_and_preserves_native_facing() {
        let (m, _, lift, _, _) = passenger();
        let at = lift.next(lift.start).unwrap();
        let entry = move |cx: Cx| -> EntryFuture {
            let mut current = lift;
            Box::pin(async move {
                current.move_to(&cx, at).await.unwrap();
                assert_eq!(current.target, at);
                Ok(Ret::new(0, 0))
            })
        };
        let run = testing::run(&entry, m, Regs::default(), |_, _| Regs {
            eax: 1,
            ..Regs::default()
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.calls.len(), 3);
        assert_eq!(run.calls[0].target, points::OBJECT_SET_VELOCITY.base);
        let pose = &run.calls[1];
        assert_eq!(pose.target, points::OBJECT_SET_TRANSFORM.base);
        assert_eq!(pose.args[0], lift.unit);
        assert_eq!(&pose.args[9..12], &at.map(f32::to_bits));
        assert_eq!(&pose.args[12..15], &[0, 1f32.to_bits(), 0]);
        let sync = &run.calls[2];
        assert_eq!(sync.target, points::PROJECTILE_COMPONENT_SYNC.base);
        assert_eq!(sync.eax, Some(lift.unit));
        assert_eq!(sync.ebx, run.calls[0].ecx);
        assert_eq!(&sync.args[..], &[0, 1, 0, 0, 0]);
    }
}
