//! Two open-kit squads at the verified ends of the published crossing.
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
            || !close(self.start, [x + 63., y, 4.])
            || !close(self.deck, p.deck)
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

fn actors(m: &dyn GuestMemory) -> Result<Vec<sim_state::ActorView>, String> {
    let mut list = Vec::new();
    sim_state::visit_ai_units(m, false, |a| list.push(a))
        .map_err(|e| format!("native actor read failed: {e:?}"))?;
    Ok(list)
}

// The AI view omits unpaired actors, player-owned units and missing pools.
// Check the raw squad as well before a squad-wide erase or an absence receipt.
#[cfg(any(feature = "rules", test))]
fn owned_slot(m: &dyn GuestMemory, squad: u16, members: &[Member]) -> Result<bool, String> {
    use guest_layout::{DatumHandle, ObjectHeader, actor, global, object, view::Datums};
    let read = |e| format!("native ownership read: {e:?}");
    let pool = Datums::<actor::Actor>::from_global(m, global::ACTORS.base)
        .map_err(read)?
        .ok_or("missing native actor pool")?;
    let units = objects::array(m)
        .map_err(read)?
        .ok_or("missing native object pool")?;
    let rows = actors(m)?;
    let mut occupied = false;
    for row in pool.live_iter(m, actor::CAPACITY).map_err(read)? {
        let (id, actor) = row.map_err(read)?;
        if actor.squad(m).map_err(read)? as u16 != squad {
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
        occupied = true;
    }
    for member in members.iter().filter(|o| o.squad == squad) {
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
            if header.flags(m).map_err(read)? & object::header::DELETE == 0
                && (header.body(m).map_err(read)? == 0 || living(m, member.unit)?)
            {
                return Err(format!("unaccounted native unit in slot {}", member.slot));
            }
        }
    }
    Ok(occupied)
}

fn living(m: &dyn GuestMemory, unit: u32) -> Result<bool, String> {
    let Some((_, b)) = objects::get(m, guest_layout::handle::DatumHandle(unit))
        .map_err(|e| format!("native unit lookup: {e:?}"))?
    else {
        return Ok(false);
    };
    Ok(b.damage_flags(m)
        .map_err(|e| format!("native damage state: {e:?}"))?
        & guest_layout::object::DEPLETED
        == 0)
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
            || w.start != self.intent.start
            || w.deck != self.intent.deck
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

    fn sample(&self, m: &dyn GuestMemory, first: bool) -> Result<(), String> {
        self.binding()?;
        let rows = actors(m)?;
        let members = &mut self.roster().members;
        if members.len() != 2 {
            return Err("native placement did not supply both squads".into());
        }
        for member in members.iter_mut() {
            if rows
                .iter()
                .any(|a| a.squad == member.squad && !member.owns(a))
            {
                return Err(format!("foreign actor in reserved slot {}", member.slot));
            }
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
            }
            member.alive = row.is_some() && living(m, member.unit)?;
            let at = if member.role == "crew" {
                self.intent.start
            } else {
                self.intent.deck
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
        Ok(())
    }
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
        self.job.sample(m, !self.activated)?;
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
        let members = &self.job.roster().members;
        json!({"phase":phase,"commit":self.commit(),"generation":self.job.intent.generation,
            "mobile":false,"actors":members,"retired":self.retired(),
            "alive":members.iter().filter(|a|a.alive && !self.retired()).count(),
            "error":error})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        let y = 23.0_f32;
        serde_json::from_value(json!({"epoch":5,"index":1,"traversal":true,"squad_size":1,
            "native":{"commit":4,"generation":1,"start":[287,y,4.051],"deck":[340,y,7.518]},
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

    #[test]
    fn erase_rechecks_raw_ownership_and_requires_proof_of_absence_on_retry() {
        use guest_layout::{
            Datum, Object, Unit,
            actor::Actor,
            global,
            testing::FakeGuest,
            view::{fake, objects::Header},
        };
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x1_0000, 4);
        let units = fake::datums::<Header>(&mut m, 0x2_0000, 4);
        m.put_u32(global::ACTORS.base, pool.array.addr)
            .put_u32(global::OBJECTS.base, units.array.addr);
        let (id, actor) = fake::push(&mut m, &pool);
        let (handle, header) = fake::push(&mut m, &units);
        let body = Object::at(0x3_0000);
        m.map(body.addr, Unit::SIZE);
        header.set_body(&mut m, body.addr).unwrap();
        actor.set_unit(&mut m, Some(handle)).unwrap();
        actor.set_squad(&mut m, 7).unwrap();
        let unit = body.as_unit();
        unit.set(&mut m, Unit::ACTOR, Datum(id.raw())).unwrap();
        unit.set(&mut m, Unit::PLAYER, Datum::NONE).unwrap();
        body.set(&mut m, Object::PARENT, Datum::NONE).unwrap();
        let roster = [Member {
            actor: id.raw(),
            unit: handle.raw(),
            ..member()
        }];
        assert!(owned_slot(&m, 7, &roster).unwrap());
        assert!(owned_slot(&m, 7, &[]).is_err());
        // A reassignment, broken reciprocal link or extra unpaired actor
        // must never turn a filtered roster into permission to erase.
        actor.set_squad(&mut m, 8).unwrap();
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
