//! Two open-kit squads facing one another across the published ramp crest.
//! The game owns their perception and movement. A binding is no proof of travel.
use super::*;
use calls::IncursionRegion;
use guest_layout::entry::Cx;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub commit: u64,
    pub generation: u64,
    pub start: Point,
    pub deck: Point,
}

impl Intent {
    pub fn check(self, p: &Plan) -> Result<(), RpcError> {
        if !(1..=4).contains(&p.index)
            || self.commit == 0
            || self.generation == 0
            || !p.traversal
            || p.squad_size != 1
            || !p.arrivals.is_empty()
        {
            return Err(invalid(
                "native needs a committed destination, one member per side and no bot arrivals",
            ));
        }
        let x = 224. + 256. * (p.index - 1) as f32;
        let y = p.deck[1];
        let close = |a: Point, b: Point| distance2(a, b) <= 0.125 * 0.125;
        if ![23., 34.].contains(&y.abs())
            || p.yard != [x + 96., 0., 4.]
            || p.deck != [x + 116., y, 7.5]
            || !close(self.start, [x + 95., y, 6.625])
            || !close(self.deck, [x + 106., y, 7.5])
            || p.to_deck
                != [
                    p.yard,
                    [x + 76., y * 0.4, 4.],
                    [x + 62., y, 4.],
                    [x + 68., y, 4.],
                    [x + 104., y, 7.5],
                    p.deck,
                ]
        {
            return Err(invalid(
                "native endpoints do not match the destination crossing",
            ));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Job {
    region: IncursionRegion,
    intent: Intent,
    index: u8,
    home: u8,
    cancelled: Arc<AtomicBool>,
    owned: Arc<Mutex<Roster>>,
}

#[derive(Clone, Default)]
struct Roster {
    // A placement may have run even if its roster read failed.
    attempted: Vec<(u8, u16)>,
    members: Vec<Member>,
    // A lost Start reply may be recovered after either actor has moved
    // or died. Preserve the first settled pair through retirement.
    placement: Option<[Member; 2]>,
}

#[derive(Clone, Debug, Serialize)]
struct Member {
    role: &'static str,
    slot: u8,
    squad: u16,
    actor: u32,
    unit: u32,
    team: u8,
    class_row: u16,
    character: u16,
    opposed_to_player: bool,
    position: Point,
    alive: bool,
}

impl Member {
    fn owns(&self, a: &sim_state::ActorView) -> bool {
        self.squad == a.squad && self.actor == a.datum && self.unit == a.unit
    }
}

impl Roster {
    fn sample(
        &mut self,
        m: &dyn GuestMemory,
        intent: Intent,
        index: u8,
        home: u8,
    ) -> Result<(), String> {
        let first = self.placement.is_none();
        if first {
            self.verify_placement(index, home)?;
        }
        sample_members(m, &mut self.members, intent, first)?;
        if first {
            let [crew, defender] = self.members.as_slice() else {
                return Err("missing verified native pair".into());
            };
            self.placement = Some([crew.clone(), defender.clone()]);
        }
        Ok(())
    }

    fn verify_placement(&self, index: u8, home: u8) -> Result<(), String> {
        let [crew, defender] = self.members.as_slice() else {
            return Err("native placement did not supply both squads".into());
        };
        let [approach, dispatch] = slots(index);
        if self.attempted.as_slice() != [(approach, crew.squad), (dispatch, defender.squad)]
            || [crew.slot, defender.slot] != [approach, dispatch]
            || [crew.role, defender.role] != ["crew", "defender"]
            || crew.squad == defender.squad
            || crew.actor as u16 == defender.actor as u16
            || crew.unit as u16 == defender.unit as u16
            || crew.team != home
            || defender.team != if home == 0 { 1 } else { 0 }
            || crew.opposed_to_player
            || !defender.opposed_to_player
            || crew.class_row != defender.class_row
            || crew.character != defender.character
        {
            return Err("native placement does not match the two reserved squads".into());
        }
        Ok(())
    }
}

fn actors(m: &dyn GuestMemory) -> Result<Vec<sim_state::ActorView>, String> {
    let mut list = Vec::new();
    sim_state::visit_ai_units(m, false, |a| list.push(a))
        .map_err(|e| format!("native actor read failed: {e:?}"))?;
    Ok(list)
}

#[cfg(any(feature = "rules", test))]
fn owned_slot(m: &dyn GuestMemory, squad: u16, members: &[Member]) -> Result<bool, String> {
    Ok(checked_rows(m, members, Some(squad))?
        .iter()
        .any(|a| a.squad == squad))
}

// Check one squad for placement/erasure, or the whole active roster. The
// filtered AI view alone cannot prove that a missing member died.
fn checked_rows(
    m: &dyn GuestMemory,
    members: &[Member],
    slot_squad: Option<u16>,
) -> Result<Vec<sim_state::ActorView>, String> {
    use guest_layout::{DatumHandle, ObjectHeader, actor, global, object, view::Datums};
    let read = |e| format!("native ownership read: {e:?}");
    let pool = Datums::<actor::Actor>::from_global(m, global::ACTORS.base)
        .map_err(read)?
        .ok_or("missing native actor pool")?;
    let units = objects::array(m)
        .map_err(read)?
        .ok_or("missing native object pool")?;
    let rows = actors(m)?;
    for row in pool.live_iter(m, actor::CAPACITY).map_err(read)? {
        let (id, actor) = row.map_err(read)?;
        let squad = actor.squad(m).map_err(read)? as u16;
        if !slot_squad.map_or_else(|| members.iter().any(|o| o.squad == squad), |s| s == squad) {
            continue;
        }
        if !rows
            .iter()
            .any(|a| a.datum == id.raw() && members.iter().any(|o| o.owns(a)))
        {
            return Err(format!(
                "foreign or unverified actor in native squad {squad}"
            ));
        }
    }
    for member in members
        .iter()
        .filter(|o| slot_squad.is_none_or(|s| s == o.squad))
    {
        if rows.iter().any(|a| member.owns(a)) {
            continue;
        }
        if pool
            .get(m, DatumHandle(member.actor))
            .map_err(read)?
            .is_some()
        {
            return Err(format!(
                "lost native actor identity in slot {}",
                member.slot
            ));
        }
        if let Some(header) = units.get(m, DatumHandle(member.unit)).map_err(read)? {
            let header = ObjectHeader::at(header.addr);
            if slot_squad.is_some() && header.flags(m).map_err(read)? & object::header::DELETE != 0
            {
                continue;
            }
            let body = header
                .object(m)
                .map_err(read)?
                .ok_or("missing native unit body")?;
            if !header
                .object_type(m)
                .map_err(read)?
                .is_some_and(|kind| kind.is_unit())
                || !body.as_unit().player(m).map_err(read)?.is_none()
                || body
                    .as_unit()
                    .actor(m)
                    .map_err(read)?
                    .get()
                    .is_some_and(|id| id != member.actor)
                || body.damage_flags(m).map_err(read)? & object::DEPLETED == 0
            {
                return Err(format!("unaccounted native unit in slot {}", member.slot));
            }
        } else if slot_squad.is_none() && member.alive {
            // Absence settles an erase. During play it needs an earlier
            // observation of depletion on this exact salted unit.
            return Err(format!(
                "lost native slot {} without death evidence",
                member.slot
            ));
        }
    }
    Ok(rows)
}

fn local_team(m: &dyn GuestMemory) -> Result<u8, String> {
    authority(m).map_err(|e| e.message)?;
    if !phantom::global().is_empty() {
        return Err("native squads require zero phantom players".into());
    }
    session::host_team(m)
        .ok()
        .flatten()
        .filter(|t| *t < 8)
        .ok_or_else(|| "no local Incursion team".into())
}

fn slots(index: u8) -> [u8; 2] {
    let first = 2 * (index - 1);
    [first, first + 1]
}

impl Job {
    fn binding(&self) -> Result<(), String> {
        let w = agent::hot::region::walk(self.region.map_epoch, self.index)
            .ok_or("missing native crossing on the live region")?;
        if w.generation != self.intent.generation
            || w.index != self.index
            || w.crew != self.intent.start
            || w.defender != self.intent.deck
        {
            return Err("native crossing generation or floor changed".into());
        }
        Ok(())
    }

    fn authorize(&self, m: &dyn GuestMemory, placing: bool) -> Result<(), String> {
        if !self.region.same_map() || local_team(m)? != self.home {
            return Err("native encounter map or team changed".into());
        }
        if placing {
            if self.cancelled.load(Ordering::Acquire) || !self.region.current() {
                return Err("native placement cancelled or superseded".into());
            }
            self.binding()?;
        }
        Ok(())
    }

    fn roster(&self) -> std::sync::MutexGuard<'_, Roster> {
        self.owned.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sample(&self, m: &dyn GuestMemory) -> Result<(), String> {
        self.binding()?;
        self.roster().sample(m, self.intent, self.index, self.home)
    }
}

fn sample_members(
    m: &dyn GuestMemory,
    members: &mut [Member],
    intent: Intent,
    first: bool,
) -> Result<(), String> {
    let [crew, defender] = members else {
        return Err("native placement did not supply both squads".into());
    };
    // Keep the last complete pair if either observation fails.
    let mut next = [crew.clone(), defender.clone()];
    let rows = checked_rows(m, &next, None)?;
    for member in &mut next {
        let row = rows.iter().find(|a| member.owns(a));
        if let Some(a) = row {
            let unit = objects::get(m, guest_layout::DatumHandle(a.unit))
                .map_err(|e| format!("native unit read: {e:?}"))?
                .ok_or("lost native unit")?
                .1;
            let unit_team = guest_layout::Unit::at(unit.addr)
                .team(m)
                .map_err(|e| format!("native unit team: {e:?}"))?;
            if a.team != member.team
                || unit_team != i16::from(member.team)
                || a.character != member.character
            {
                return Err(format!(
                    "native team or class mismatch in slot {}",
                    member.slot
                ));
            }
            member.position = a.position;
            let alive = unit
                .damage_flags(m)
                .map_err(|e| format!("native damage state: {e:?}"))?
                & guest_layout::object::DEPLETED
                == 0;
            if alive && !member.alive {
                return Err(format!("native slot {} revived unexpectedly", member.slot));
            }
            member.alive = alive;
        } else {
            // checked_rows verified a depleted body or a known death.
            member.alive = false;
        }
        let at = if member.role == "crew" {
            intent.start
        } else {
            intent.deck
        };
        if !member.position.iter().all(|v| v.is_finite())
            || first && (!member.alive || distance2(at, member.position) > 1.0)
        {
            return Err(format!(
                "native slot {} did not settle on its start",
                member.slot
            ));
        }
    }
    members.clone_from_slice(&next);
    Ok(())
}

#[cfg(feature = "rules")]
mod runtime;
#[cfg(feature = "rules")]
pub(super) use runtime::ready;

#[cfg(not(feature = "rules"))]
pub(super) fn ready(_: &dyn GuestMemory) -> Result<(), String> {
    Err("native Incursion needs the game rules runtime".into())
}

// A failed erase waits for a new, authorized Stop. Keep the ticket separate:
// guest access can fail while an earlier call is still in flight.
pub(super) enum Retirement {
    Open,
    Failed(String),
    Confirmed,
}

impl Retirement {
    pub fn retry(&mut self, authorize: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        if matches!(self, Self::Failed(_)) {
            authorize()?;
            *self = Self::Open;
        }
        Ok(())
    }

    pub fn error(&self) -> Option<&String> {
        match self {
            Self::Failed(error) => Some(error),
            _ => None,
        }
    }
}

struct Ticket {
    call: PendingCall,
    cleanup: bool,
}

pub(super) struct Native {
    job: Job,
    pending: Option<Ticket>,
    pub retirement: Retirement,
    pub activated: bool,
    pub failure: Option<String>,
}

impl Native {
    pub fn start(
        ctx: &mut GameCtx<'_>,
        p: &Plan,
        intent: Intent,
        calls: &Shared,
    ) -> Result<Self, RpcError> {
        let region = IncursionRegion::bind(ctx, intent.commit).map_err(unavailable)?;
        let home = ctx
            .read_guest(|m| ready(m).and_then(|_| local_team(m)))?
            .map_err(unavailable)?;
        let job = Job {
            region,
            intent,
            index: p.index as u8,
            home,
            cancelled: Arc::default(),
            owned: Arc::default(),
        };
        job.binding().map_err(unavailable)?;
        let pending = Self::queue(calls, job.clone(), false).map_err(unavailable)?;
        Ok(Self {
            job,
            pending: Some(pending),
            retirement: Retirement::Open,
            activated: false,
            failure: None,
        })
    }

    fn queue(calls: &Shared, job: Job, cleanup: bool) -> Result<Ticket, String> {
        let call = calls::submit_incursion(calls, move |cx: Cx, scratch| {
            let job = job.clone();
            async move {
                #[cfg(feature = "rules")]
                {
                    let result = if cleanup {
                        job.erase(&cx).await
                    } else {
                        job.place(&cx, scratch).await
                    };
                    result
                        .map(|_| Value::Null)
                        .map_err(|e| unavailable(e.to_string()))
                }
                #[cfg(not(feature = "rules"))]
                {
                    let _ = (cx, scratch, job, cleanup);
                    Err(unavailable("game rules runtime unavailable"))
                }
            }
        })?;
        Ok(Ticket { call, cleanup })
    }

    pub fn retry_cleanup(&mut self, m: &dyn GuestMemory) -> Result<(), String> {
        self.retirement.retry(|| self.job.authorize(m, false))
    }
    pub fn retired(&self) -> bool {
        matches!(self.retirement, Retirement::Confirmed)
    }
    pub fn cancel(&self) {
        self.job.cancelled.store(true, Ordering::Release);
    }
    pub fn commit(&self) -> u64 {
        self.job.region.commit
    }

    // Keep ownership of a drained ticket until its guest calls settle. A
    // cancelled or partially successful placement still needs reconciliation.
    pub fn advance(&mut self, m: &dyn GuestMemory, calls: &Shared) -> Result<(), String> {
        if !matches!(self.retirement, Retirement::Open) {
            return Ok(());
        }
        if let Some(ticket) = &self.pending {
            let Some(result) = ticket.call.outcome() else {
                return Ok(());
            };
            let cleanup = ticket.cleanup;
            self.pending = None;
            if cleanup {
                result.map_err(|e| e.message)?;
                for member in &mut self.job.roster().members {
                    member.alive = false;
                }
                self.retirement = Retirement::Confirmed;
                return Ok(());
            }
            if let Err(e) = result
                && !self.job.cancelled.load(Ordering::Acquire)
            {
                return Err(e.message);
            }
        }
        if self.job.cancelled.load(Ordering::Acquire) {
            if self.job.roster().attempted.is_empty() {
                self.retirement = Retirement::Confirmed;
            } else {
                self.pending = Some(Self::queue(calls, self.job.clone(), true)?);
            }
            return Ok(());
        }
        self.job.authorize(m, false)?;
        #[cfg(feature = "rules")]
        runtime::active(m)?;
        self.job.sample(m)?;
        self.activated = true;
        Ok(())
    }

    pub fn view(&self) -> Value {
        let error = self.retirement.error().or(self.failure.as_ref());
        let phase = if error.is_some() {
            "failed"
        } else if self.retired() {
            "stopped"
        } else if self.job.cancelled.load(Ordering::Acquire) {
            "stopping"
        } else if self.activated {
            "active"
        } else {
            "placing"
        };
        let roster = self.job.roster();
        let members = &roster.members;
        json!({"phase":phase,"commit":self.commit(),"generation":self.job.intent.generation,
            "placement":roster.placement.as_ref(),
            "mobile":false,"actors":members,"retired":self.retired(),
            "alive":members.iter().filter(|a|a.alive && !self.retired()).count(),
            "error":error})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{
        Datum, DatumHandle, Object, Unit,
        actor::Actor,
        global, object,
        testing::FakeGuest,
        view::{Datums, fake, objects::Header},
    };

    fn plan() -> Plan {
        let y = 23.0_f32;
        serde_json::from_value(json!({"epoch":5,"index":1,"traversal":true,"squad_size":1,
            "native":{"commit":4,"generation":1,"start":[319,y,6.625],"deck":[330,y,7.5]},
            "yard":[320,0,4],"deck":[340,y,7.5],"exit":[480,0,4],
            "target":"yard","objective":"deck",
            "to_deck":[[320,0,4],[300,y*0.4,4],[286,y,4],[292,y,4],[328,y,7.5],[340,y,7.5]]
        }))
        .unwrap()
    }

    #[test]
    fn native_starts_are_bound_to_the_actual_slot_and_upper_floor_without_bot_seats() {
        let p = plan();
        p.check().unwrap();
        assert!(Encounter::new(p, 1, 1).pilot.is_none());
        assert_eq!(
            (1..=4).flat_map(slots).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        for change in [
            (|p: &mut Plan| p.index = 2) as fn(&mut Plan),
            |p| p.native.as_mut().unwrap().deck[2] = 4.,
            |p| p.native.as_mut().unwrap().deck = p.deck,
            |p| p.native.as_mut().unwrap().start = [287., 23., 4.051],
            |p| p.native.as_mut().unwrap().generation = 0,
            |p| p.native.as_mut().unwrap().commit = 0,
            |p| p.native.as_mut().unwrap().start[1] = -23.,
            |p| p.to_deck.clear(),
            |p| p.squad_size = 2,
            |p| p.arrivals.push([1.; 3]),
            |p| p.traversal = false,
        ] {
            let mut p = plan();
            change(&mut p);
            assert!(p.check().is_err());
        }
    }

    fn member() -> Member {
        Member {
            role: "crew",
            slot: 0,
            squad: 7,
            actor: 0x10001,
            unit: 0x20002,
            team: 0,
            position: [0.; 3],
            alive: true,
            class_row: 0,
            character: 2,
            opposed_to_player: false,
        }
    }

    #[test]
    fn only_a_fresh_authorized_stop_reopens_failed_cleanup() {
        let mut state = Retirement::Failed("erase failed".into());
        assert!(state.retry(|| Err("authority changed".into())).is_err());
        assert_eq!(state.error().map(String::as_str), Some("erase failed"));
        state.retry(|| Ok(())).unwrap();
        assert!(matches!(state, Retirement::Open));
        state.retry(|| panic!("duplicate stop")).unwrap();
        state = Retirement::Confirmed;
        state.retry(|| panic!("already retired")).unwrap();
        assert!(matches!(state, Retirement::Confirmed));
    }

    fn active_pair() -> (FakeGuest, Datums<Actor>, Datums<Header>, [Member; 2]) {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x1_0000, 4);
        let units = fake::datums::<Header>(&mut m, 0x2_0000, 4);
        m.put_u32(global::ACTORS.base, pool.array.addr)
            .put_u32(global::OBJECTS.base, units.array.addr);
        let intent = plan().native.unwrap();
        let mut roster: [Member; 2] = std::array::from_fn(|i| {
            let (id, actor) = fake::push(&mut m, &pool);
            let (handle, header) = fake::push(&mut m, &units);
            let body = Object::at(0x3_0000 + i as u32 * 0x1000);
            m.map(body.addr, Unit::SIZE);
            header.set_body(&mut m, body.addr).unwrap();
            actor.set_unit(&mut m, Some(handle)).unwrap();
            actor.set_squad(&mut m, 7 + i as u32).unwrap();
            actor.set_team(&mut m, i as i16).unwrap();
            actor
                .set_character(&mut m, Some(DatumHandle(0x9000_0002)))
                .unwrap();
            let unit = body.as_unit();
            unit.set(&mut m, Unit::ACTOR, Datum(id.raw())).unwrap();
            unit.set(&mut m, Unit::PLAYER, Datum::NONE).unwrap();
            unit.set(&mut m, Unit::TEAM, i as i16).unwrap();
            body.set(&mut m, Object::PARENT, Datum::NONE).unwrap();
            body.set(&mut m, Object::POSITION, [intent.start, intent.deck][i])
                .unwrap();
            Member {
                actor: id.raw(),
                unit: handle.raw(),
                squad: 7 + i as u16,
                role: ["crew", "defender"][i],
                slot: i as u8,
                team: i as u8,
                opposed_to_player: i == 1,
                ..member()
            }
        });
        sample_members(&m, &mut roster, intent, true).unwrap();
        (m, pool, units, roster)
    }

    #[test]
    fn placement_requires_distinct_identities_in_the_two_attempted_slots() {
        let (_, _, _, pair) = active_pair();
        let mut roster = Roster {
            attempted: vec![(0, 7), (1, 8)],
            members: pair.to_vec(),
            placement: None,
        };
        roster.verify_placement(1, 0).unwrap();
        assert!(roster.verify_placement(2, 0).is_err());
        assert!(roster.verify_placement(1, 1).is_err());
        roster.members[1].actor = pair[0].actor;
        assert!(roster.verify_placement(1, 0).is_err());
        roster.members[1] = pair[1].clone();
        roster.members[1].unit = pair[0].unit;
        assert!(roster.verify_placement(1, 0).is_err());
        roster.members[1] = pair[1].clone();
        roster.attempted.pop();
        assert!(roster.verify_placement(1, 0).is_err());
    }

    #[test]
    fn placement_is_recorded_only_after_settling_and_survives_movement_and_loss() {
        let (mut m, _, _, pair) = active_pair();
        let intent = plan().native.unwrap();
        let mut roster = Roster {
            attempted: vec![(0, 7), (1, 8)],
            members: pair.to_vec(),
            placement: None,
        };
        let crew = Object::at(0x3_0000);
        let mut moved = intent.start;
        moved[0] += 2.;
        crew.set(&mut m, Object::POSITION, moved).unwrap();
        assert!(roster.sample(&m, intent, 1, 0).is_err());
        assert!(roster.placement.is_none());
        crew.set(&mut m, Object::POSITION, intent.start).unwrap();
        roster.sample(&m, intent, 1, 0).unwrap();
        crew.set(&mut m, Object::POSITION, moved).unwrap();
        Object::at(0x3_1000)
            .set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
            .unwrap();
        roster.sample(&m, intent, 1, 0).unwrap();
        let placement = roster.placement.as_ref().unwrap();
        assert_eq!(placement[0].position, intent.start);
        assert!(placement[1].alive);
        assert_eq!(roster.members[0].position, moved);
        assert!(!roster.members[1].alive);
    }

    #[test]
    fn active_samples_refuse_lost_pools_and_links_without_publishing_a_death() {
        let (mut m, pool, units, mut roster) = active_pair();
        let intent = plan().native.unwrap();
        for (global, addr) in [
            (global::ACTORS.base, pool.array.addr),
            (global::OBJECTS.base, units.array.addr),
        ] {
            m.put_u32(global, 0);
            assert!(sample_members(&m, &mut roster, intent, false).is_err());
            m.put_u32(global, addr);
        }
        let unit = Object::at(0x3_1000).as_unit();
        unit.set(&mut m, Unit::ACTOR, Datum::NONE).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(owned_slot(&m, 8, &roster).is_err());
        unit.set(&mut m, Unit::ACTOR, Datum(roster[1].actor))
            .unwrap();
        unit.set(&mut m, Unit::PLAYER, Datum(0x10001)).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(owned_slot(&m, 8, &roster).is_err());
        unit.set(&mut m, Unit::PLAYER, Datum::NONE).unwrap();
        pool.array
            .delete(&mut m, DatumHandle(roster[1].actor))
            .unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        units
            .array
            .delete(&mut m, DatumHandle(roster[1].unit))
            .unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(roster.iter().all(|member| member.alive));
        assert!(!owned_slot(&m, 8, &roster).unwrap());
    }

    #[test]
    fn active_samples_record_depletion_once_and_accept_subsequent_corpse_removal() {
        let (mut m, pool, units, mut roster) = active_pair();
        let intent = plan().native.unwrap();
        let body = Object::at(0x3_0000);
        body.set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
            .unwrap();
        let other = Object::at(0x3_1000).as_unit();
        other.set(&mut m, Unit::TEAM, 0).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(roster[0].alive);
        other.set(&mut m, Unit::TEAM, 1).unwrap();
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert!(!roster[0].alive && roster[1].alive);
        body.set(&mut m, Object::DAMAGE_FLAGS, 0).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        body.set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
            .unwrap();
        pool.array
            .delete(&mut m, DatumHandle(roster[0].actor))
            .unwrap();
        body.as_unit()
            .set(&mut m, Unit::ACTOR, Datum::NONE)
            .unwrap();
        sample_members(&m, &mut roster, intent, false).unwrap();
        units
            .array
            .delete(&mut m, DatumHandle(roster[0].unit))
            .unwrap();
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert!(!roster[0].alive && roster[1].alive);
        // The game can release the actor before we see the depleted unit.
        pool.array
            .delete(&mut m, DatumHandle(roster[1].actor))
            .unwrap();
        other.set(&mut m, Unit::ACTOR, Datum::NONE).unwrap();
        Object::at(other.addr)
            .set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
            .unwrap();
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert!(!roster[1].alive);
    }

    #[test]
    fn hidden_foreign_actor_prevents_active_sampling_and_squad_erasure() {
        let (mut m, pool, _, mut roster) = active_pair();
        let (_, extra) = fake::push(&mut m, &pool);
        extra.set_squad(&mut m, 8).unwrap();
        extra.set_unit(&mut m, None).unwrap();
        assert!(sample_members(&m, &mut roster, plan().native.unwrap(), false).is_err());
        assert!(owned_slot(&m, 8, &roster).is_err());
        assert!(owned_slot(&m, 7, &roster).unwrap());
    }

    #[test]
    fn erase_rechecks_raw_ownership_and_requires_proof_of_absence_on_retry() {
        let (mut m, pool, units, roster) = active_pair();
        let id = DatumHandle(roster[0].actor);
        let handle = DatumHandle(roster[0].unit);
        let actor = pool.get(&m, id).unwrap().unwrap();
        let unit = Object::at(0x3_0000).as_unit();
        assert!(owned_slot(&m, 7, &roster).unwrap());
        assert!(owned_slot(&m, 7, &[]).is_err());
        // A reassignment, broken reciprocal link or extra unpaired actor
        // must never turn a filtered roster into permission to erase.
        actor.set_squad(&mut m, 9).unwrap();
        assert!(owned_slot(&m, 7, &roster).is_err());
        actor.set_squad(&mut m, 7).unwrap();
        unit.set(&mut m, Unit::ACTOR, Datum::NONE).unwrap();
        assert!(owned_slot(&m, 7, &roster).is_err());
        unit.set(&mut m, Unit::ACTOR, Datum(id.raw())).unwrap();
        let (foreign, extra) = fake::push(&mut m, &pool);
        extra.set_squad(&mut m, 7).unwrap();
        extra.set_unit(&mut m, None).unwrap();
        assert!(owned_slot(&m, 7, &roster).is_err());
        pool.array.delete(&mut m, foreign).unwrap();
        assert!(owned_slot(&m, 7, &roster).unwrap());
        pool.array.delete(&mut m, id).unwrap();
        assert!(owned_slot(&m, 7, &roster).is_err());
        units.array.delete(&mut m, handle).unwrap();
        assert!(!owned_slot(&m, 7, &roster).unwrap());
        m.put_u32(global::ACTORS.base, 0);
        assert!(owned_slot(&m, 7, &roster).is_err());
    }

    #[test]
    fn reused_units_or_actor_slots_never_authorize_squad_cleanup() {
        let own = member();
        let row = sim_state::ActorView {
            datum: own.actor,
            unit: own.unit,
            entity: u32::MAX,
            character: 2,
            squad: 7,
            team: 0,
            posture: 0,
            combat_status: 1,
            position: [0.; 3],
            control: None,
        };
        assert!(own.owns(&row));
        assert!(!own.owns(&sim_state::ActorView {
            datum: 0x20001,
            ..row
        }));
        assert!(!own.owns(&sim_state::ActorView {
            unit: 0x30002,
            ..row
        }));
        assert!(!own.owns(&sim_state::ActorView { squad: 8, ..row }));
    }
}
