//! A Marine holds the approach behind the player entering the ramp.
//! The game owns their perception and movement. A binding is no proof of travel.
use super::*;
use agent_proto::hot::incursion_in_transit as in_transit;
use agent::hot::region::{
    FORMATIONS, LANDING_GUARDS, MAX_DEFENDERS, RAMP_START, environment, formation, profile,
};
use calls::IncursionRegion;
use guest_layout::entry::Cx;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "rules")]
mod column;
#[cfg(feature = "rules")]
pub(super) mod arrival;
#[cfg(feature = "rules")]
pub(super) mod extraction;
#[cfg(feature = "rules")]
mod convoy;
#[cfg(feature = "rules")]
mod bastion;
#[cfg(feature = "rules")]
mod carrier;
#[cfg(feature = "rules")]
mod orders;
#[cfg(feature = "rules")]
mod flag;
#[cfg(feature = "rules")]
pub(super) mod flyover;
#[cfg(feature = "rules")]
mod lift;
#[cfg(feature = "rules")]
mod pickups;
#[cfg(feature = "rules")]
mod reinforcement;

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Outpost {
    lookout: Option<Point>,
    supply: Option<[Point; 2]>,
}

impl Outpost {
    pub(super) fn valid(self, [x, y, _]: Point) -> bool {
        let valid = |p: Point| (1. ..=16.).contains(&p[2]) && (10. ..=54.).contains(&(p[1] * y.signum()));
        self.lookout.is_none_or(|p| valid(p) && (56. ..=86.).contains(&(x - p[0])))
            && self.supply.is_none_or(|[a, b]| valid(a) && valid(b) && (18. ..=51.).contains(&(x-a[0]))
                && b[0] == a[0]+2. && b[1] == a[1]+y.signum() && (b[2]-a[2]).abs() < 0.32)
    }
}

// A westbound delivery on the middle of this site's checked drive.
// The course cannot extend across the next streaming boundary.
pub(super) fn check_drive(p: &Plan) -> Result<(), RpcError> {
    let valid = cfg!(feature = "rules") && p.optional_challenge() && p.squad_size >= 10
        && (1..=4).contains(&p.index) && p.convoy.len() == 29
        && p.convoy.iter().enumerate().all(|(i, &[x,y,z])| {
            x == 224. + 256. * (p.index - 1) as f32 + 184. - 4. * i as f32
                && y.abs() <= 60. && (-8. ..=16.).contains(&z)
        })
        && p.convoy.windows(2).all(|p| distance2(p[0],p[1]) <= 144.);
    if valid { Ok(()) } else { Err(invalid("invalid native convoy drive")) }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    /// Only a return names the physical site separately from the encounter.
    #[serde(default)]
    pub site: Option<u8>,
    pub commit: u64,
    pub generation: u64,
    pub start: Point,
    pub deck: Point,
    #[serde(default)]
    pub formation: u8,
}

impl Intent {
    pub(super) fn site_for(self, index: u32) -> Result<u8, RpcError> {
        match (index, self.site) {
            (1..=4, None) => Ok(index as u8),
            (5.., Some(site @ 1..=4)) => Ok(site),
            _ => Err(invalid(
                "native.site is required only on returns and must be 1..4",
            )),
        }
    }

    fn matches_walk(self, site: u8, walk: &agent::hot::region::Walk) -> bool {
        walk.generation == self.generation
            && walk.index == site
            && walk.y as f32 == self.deck[1]
            && walk.start == self.start
            && walk.defender == self.deck
    }

    // The walk binding sampled each of these sites on its own surface.
    fn post(self, i: usize) -> Point {
        if i == 0 {
            return self.start;
        }
        formation(self.deck, self.formation).expect("checked native formation")[i - 1]
    }

    pub fn check(self, p: &Plan) -> Result<(), RpcError> {
        if self.formation >= FORMATIONS {
            return Err(invalid("unknown native formation"));
        }
        let site = self.site_for(p.index)?;
        if self.commit == 0
            || self.generation == 0
            || !p.traversal
            || !(1..=MAX_DEFENDERS).contains(&usize::from(p.squad_size))
            || !p.arrivals.is_empty()
        {
            return Err(invalid(
                "native needs a committed destination, 1..13 defenders and no bot arrivals",
            ));
        }
        let x = 224. + 256. * f32::from(site - 1);
        let y = p.deck[1];
        let (turn, floor, rise) = profile(y as i32)
            .filter(|_| y == y as i32 as f32)
            .ok_or_else(|| invalid("unknown native flight offset"))?;
        let foot = x + turn;
        let top = floor + rise;
        // The floor cast can land on paint or a control plate. It never
        // changes XY, which also identifies the flight used for formation.
        let close = |a: Point, b: Point| a[..2] == b[..2] && (a[2] - b[2]).abs() <= 0.125;
        if p.deck != [foot + 54., y, top]
            || !close(self.start, [foot + 1., y, floor])
            || !close(self.deck, [foot + 52., y, top])
        {
            return Err(invalid("native endpoints do not match the bound flight"));
        }
        if let Some(route) = environment::route(site, y as i32) {
            if route.outbound.first() != Some(&p.yard)
                || route.outbound.last() != Some(&p.deck)
                || route.outbound != p.to_deck
            {
                return Err(invalid("native walk does not match the environment"));
            }
            if p.sequence == Sequence::Relay {
                if p.intel.is_none()
                    || p.intel.as_ref() != route.intel.last()
                    || p.guide_walk.as_ref() != Some(&route.intel)
                {
                    return Err(invalid("relay requires the environment's stores route"));
                }
            } else if p.guide_walk.is_some() {
                return Err(invalid("this crossing has no dispatch shortcut"));
            }
            return Ok(());
        }
        if ![23., 34.].contains(&y.abs())
            || p.yard != [x + 96., 0., 4.]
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
        if let Some(at) = p.intel {
            let stores = [p.deck[0] + 6., y + 3.5 * y.signum(), floor + 0.03];
            if !matches!(distance2(at, stores), d if d <= 0.0001) {
                return Err(invalid("intel must be at the native relay stores"));
            }
        }
        if let Some(walk) = &p.guide_walk
            && !valid_guide(p, walk)
        {
            return Err(invalid("guide_walk does not match the native objective"));
        }
        Ok(())
    }
}

// Keep the checked player shortcut separate from the packed AI flight.
fn valid_guide(p: &Plan, walk: &[Point]) -> bool {
    let [x, y, top] = p.deck;
    let sign = y.signum();
    if p.sequence == Sequence::Single {
        return y.abs() == 23.
            && walk
                == [
                    p.yard,
                    [x - 10.85, sign * 3., 4.],
                    [x - 10.85, sign * 19.35, top],
                    [x - 10.85, y, top],
                    p.deck,
                ];
    }
    let Some(intel) = p.intel else { return false };
    // The three checked aisles turn around different pairs of bulkheads.
    let at = |u, v| [x - 116. + u, y + sign * v, 4.03];
    [(4.2, 117., 2.4), (2.4, 118., 4.2), (4.2, 116.25, 4.2)]
        .into_iter()
        .any(|(first, middle, last)| {
            let mut expected = vec![
                p.yard,
                [x - 4.6, sign * 3., 4.],
                at(111.4, -7.5),
                at(111.4, 0.),
                at(113., 0.),
                at(113., first),
                at(middle, first),
            ];
            if first != last {
                expected.push(at(middle, last));
            }
            expected.extend([at(122., last), intel]);
            walk == expected.as_slice()
        })
}

#[derive(Clone)]
struct Job {
    region: IncursionRegion,
    intent: Intent,
    yard: Point,
    site: u8,
    defenders: u8,
    home: u8,
    cancelled: Arc<AtomicBool>,
    #[cfg(feature = "rules")]
    completed: Arc<AtomicBool>,
    owned: Arc<Mutex<Roster>>,
    #[cfg(feature = "rules")]
    reward_room: bool,
    #[cfg(feature = "rules")]
    island_camp: bool,
}

#[derive(Clone, Default)]
struct Roster {
    sniper: bool,
    #[cfg(feature = "rules")]
    beach: Patrol,
    #[cfg(feature = "rules")]
    camp: Patrol,
    #[cfg(feature = "rules")]
    bastion: bastion::Station,
    #[cfg(feature = "rules")]
    convoy: convoy::Traffic,
    #[cfg(feature = "rules")]
    flag: Option<flag::Flag>,
    #[cfg(feature = "rules")]
    pickups: Vec<pickups::Pickup>,
    #[cfg(feature = "rules")]
    reserve: reinforcement::Reserve,
    // A placement may have run even if its roster read failed.
    attempted: Vec<(u8, u16)>,
    members: Vec<Member>,
    // A lost Start reply may be recovered after any actor has moved
    // or died. Preserve the first settled roster through retirement.
    placement: Option<Vec<Member>>,
}

// Optional sentries are independent of both mainland losses and wave seats.
#[cfg(feature = "rules")]
#[derive(Clone, Default, Serialize)]
struct Patrol {
    #[serde(skip)]
    attempted: Vec<(u8, u16)>,
    members: Vec<Member>,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct Member {
    role: &'static str,
    slot: u8,
    squad: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    rider_squad: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    driver_of: Option<u32>,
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
    fn same_pair(&self, a: &sim_state::ActorView) -> bool {
        self.actor == a.datum && self.unit == a.unit
    }

    fn owns(&self, a: &sim_state::ActorView) -> bool {
        self.squad == a.squad && self.same_pair(a)
    }

    // A seat transfer changes squad membership, never our erase authority.
    // visit_ai_units already verified reciprocal salted links and no player.
    fn verified_rider(&self, m: &dyn GuestMemory, a: &sim_state::ActorView) -> Result<bool, String> {
        use guest_layout::{DatumHandle, Unit, object::DEPLETED};
        let read = |e| format!("native rider read: {e:?}");
        if (self.role != "crew" && self.driver_of.is_none()) || !self.same_pair(a)
            || self.team != a.team || self.character != a.character
        {
            return Ok(false);
        }
        let Some((objects::BIPED, body)) = objects::get(m, DatumHandle(a.unit)).map_err(read)? else {
            return Ok(false);
        };
        let unit = Unit::at(body.addr);
        if unit.team(m).map_err(read)? != i16::from(self.team) {
            return Ok(false);
        }
        // A confirmed transfer survives dismount, including on Stop.
        if self.rider_squad == Some(a.squad) {
            return Ok(true);
        }
        let Some(parent) = body.parent(m).map_err(read)? else {
            return Ok(false);
        };
        if self.driver_of.is_some_and(|id| parent.raw() != id) {
            return Ok(false);
        }
        let Some((objects::VEHICLE, vehicle)) = objects::get(m, parent).map_err(read)? else {
            return Ok(false);
        };
        Ok(unit.seat(m).map_err(read)? >= 0
            && vehicle.damage_flags(m).map_err(read)? & DEPLETED == 0)
    }
}

// The Open palette reserves row zero. A Marine leads the player side,
// a campaign Elite leads each group, and the remaining posts are Grunts.
fn class_row(i: usize) -> u16 {
    match i {
        0 => 1,
        1 => 2,
        _ if i == LANDING_GUARDS + 1 || i == RAMP_START + 1 => 2,
        _ => 3,
    }
}

impl Roster {
    // Post ten guards the last corner of the upper landing, facing down
    // the flight. Preserve the officer, patrol and mobile team budgets.
    fn post_class(&self, i: usize) -> u16 {
        if self.sniper && i == RAMP_START + 3 { 4 } else { class_row(i) }
    }

    fn officer(&self) -> Option<Point> {
        // The first defender owns the role for this visit. A surviving
        // stores or ramp Elite never inherits it when the officer dies.
        self.placement.as_ref()?;
        self.members
            .get(1)
            .filter(|m| m.alive && m.opposed_to_player && m.class_row == 2)
            .map(|m| m.position)
    }

    #[cfg(feature = "rules")]
    fn defense_marine(&self, count: u8) -> Option<Point> {
        // Only a complete, settled mainland placement establishes the roles.
        // A transfer can change a squad's orders, never a post's identity.
        let placed = self.placement.as_deref()?;
        if !(12..=MAX_DEFENDERS as u8).contains(&count)
            || placed.len() != 1 + usize::from(count)
            || self.members.len() != placed.len()
        {
            return None;
        }
        for (i, (original, current)) in placed.iter().zip(&self.members).enumerate() {
            if (original.slot, original.actor, original.unit)
                != (current.slot, current.actor, current.unit)
                || !current.position.iter().all(|v| v.is_finite())
            {
                return None;
            }
            if orders::duty(count, i) == orders::Duty::Strike
                && (!current.opposed_to_player || current.role != "defender" || current.driver_of.is_some())
            {
                return None;
            }
        }
        let marine = &self.members[0];
        (marine.alive && marine.role == "crew" && !marine.opposed_to_player && marine.class_row == 1)
            .then_some(marine.position)
    }

    #[cfg(feature = "rules")]
    fn defense(&self, count: u8) -> Option<(Point, Vec<(usize, Point)>, u8)> {
        let marine = self.defense_marine(count)?;
        let mut living = Vec::with_capacity(3);
        let mut total = 0;
        for (i, member) in self.members.iter().enumerate() {
            if orders::duty(count, i) == orders::Duty::Strike {
                total += 1;
                if member.alive {
                    living.push((i, member.position));
                }
            }
        }
        // An empty living list is evidence of a clear only after deployment.
        (2..=3).contains(&total).then_some((marine, living, total))
    }

    fn stores_alive(&self) -> usize {
        if self.placement.is_none() {
            return 0;
        }
        self.members
            .iter()
            .skip(1)
            .enumerate()
            .filter(|(i, m)| {
                m.alive && m.opposed_to_player && agent::hot::region::defender_surface(*i) == 4
            })
            .count()
    }

    fn sample(
        &mut self,
        m: &dyn GuestMemory,
        intent: Intent,
        index: u8,
        home: u8,
        defenders: u8,
    ) -> Result<(), String> {
        let first = self.placement.is_none();
        if first {
            self.verify_placement(index, home, defenders)?;
        }
        sample_members(m, &mut self.members, intent, first)?;
        #[cfg(feature = "rules")]
        for patrol in [&mut self.beach, &mut self.camp] {
            if !patrol.members.is_empty()
                && patrol.error.is_none()
                && let Err(error) = sample_members(m, &mut patrol.members, intent, false)
            {
                patrol.error = Some(error);
            }
        }
        if first {
            self.placement = Some(self.members.clone());
        }
        Ok(())
    }

    fn verify_placement(&self, index: u8, home: u8, defenders: u8) -> Result<(), String> {
        if !(1..=MAX_DEFENDERS).contains(&usize::from(defenders))
            || self.members.len() != 1 + usize::from(defenders)
            || self.attempted.len() != self.members.len()
        {
            return Err("native placement did not supply all requested squads".into());
        }
        let away = agent_proto::hot::incursion_defender_team(home);
        for (i, (member, slot)) in self.members.iter().zip(slots(index)).enumerate() {
            if self.attempted[i] != (slot, member.squad)
                || member.slot != slot
                || member.role != (if i == 0 { "crew" } else { "defender" })
                || member.team != (if i == 0 { home } else { away })
                || member.opposed_to_player != (i != 0)
                || member.class_row != self.post_class(i)
                || member.character == u16::MAX
                || self.members[..i].iter().any(|other| {
                    (member.class_row == other.class_row) != (member.character == other.character)
                        || member.squad == other.squad
                        || member.actor as u16 == other.actor as u16
                        || member.unit as u16 == other.unit as u16
                })
            {
                return Err(format!("native placement does not match reserved slot {slot}"));
            }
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
        if let Some(a) = rows.iter().find(|a| member.same_pair(a)) {
            if member.owns(a)
                || (!members.iter().any(|o| o.squad == a.squad)
                    && member.verified_rider(m, a)?)
            {
                continue;
            }
            return Err(format!(
                "unverified native transfer in slot {} from squad {} to {}",
                member.slot, member.squad, a.squad
            ));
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

fn post_yaw(i: usize, [x, y, _]: Point, approach: Point, yard: Point) -> f32 {
    if i == 0 {
        return 0.;
    }
    match agent::hot::region::defender_surface(i - 1) {
        3 => std::f32::consts::PI,
        // Face the two doorways toward the yard.
        4 => -y.signum() * std::f32::consts::FRAC_PI_2,
        // Cover the road even if the player takes the opposite fork.
        _ if i == LANDING_GUARDS => (yard[1] - y).atan2(yard[0] - x),
        _ => (approach[1] - y).atan2(approach[0] - x),
    }
}

#[test]
fn sentries_watch_the_arrival_fork_while_guards_face_the_crest() {
    let post = [310., 23., 6.];
    for y in [-34., 34.] {
        let approach = [280., y, 4.];
        let yard = [320., 0., 4.];
        assert_eq!(post_yaw(0, post, approach, yard), 0.);
        assert_eq!(post_yaw(RAMP_START + 3, post, approach, yard), std::f32::consts::PI);
        assert_eq!(class_row(LANDING_GUARDS), 3);
        assert_eq!(class_row(RAMP_START + 3), 3);
        let yaw = post_yaw(RAMP_START + 1, post, approach, yard);
        let road = post_yaw(LANDING_GUARDS, post, approach, yard);
        assert!(road.cos() > 0. && road.sin() < 0.);
        assert!(yaw.cos() < 0.);
        assert_eq!(yaw.sin().signum(), y.signum());
    }
}

fn garrison(count: u8) -> u8 {
    (1..=usize::from(count)).filter(|&i| !in_transit(count, i)).count() as u8
}

fn slots(site: u8) -> [u8; MAX_DEFENDERS + 1] {
    // Returns can reuse the same bank. Retirement and owned_slot must
    // prove that every reused squad is empty before the next placement.
    let first = ((site - 1) % 2) * (MAX_DEFENDERS as u8 + 1);
    std::array::from_fn(|i| first + i as u8)
}

// Region binding already sweeps a standing body against the entire live
// ramp and landing. Check movable objects too, including unoccupied vehicles.
pub(super) fn clear_post(m: &dyn GuestMemory, point: Point) -> Result<(), String> {
    clearance(m, point, false, 1.6, None)
}

// The six reusable drop posts can otherwise all be blocked by the six
// defeated soldiers, leaving an earned pod waiting indefinitely.
pub(super) fn clear_drop(m: &dyn GuestMemory, point: Point) -> Result<(), String> {
    clearance(m, point, true, 1.6, None)
}

fn clearance(
    m: &dyn GuestMemory,
    point: Point,
    allow_bodies: bool,
    height: f32,
    ignore: Option<u32>,
) -> Result<(), String> {
    if obstacle(m, point, allow_bodies, height, ignore)?.is_some() {
        return Err("native start blocked by a unit or crate".into());
    }
    Ok(())
}

fn obstacle(
    m: &dyn GuestMemory,
    point: Point,
    allow_bodies: bool,
    height: f32,
    ignore: Option<u32>,
) -> Result<Option<u32>, String> {
    use guest_layout::{ObjectHeader, object::ObjectType};
    let read = |e| format!("native clearance read: {e:?}");
    let pool = objects::array(m).map_err(read)?.ok_or("missing native object pool")?;
    for row in pool.live_iter_all(m).map_err(read)? {
        let (id, header) = row.map_err(read)?;
        if Some(id.raw()) == ignore {
            continue;
        }
        let h = ObjectHeader::at(header.addr);
        let kind = h.object_type(m).map_err(read)?;
        let airborne = height > 1.6;
        if !(matches!(kind, Some(ObjectType::Biped | ObjectType::Vehicle | ObjectType::Crate))
            || airborne && matches!(kind, Some(ObjectType::Machine | ObjectType::Creature | ObjectType::Scenery)))
        {
            continue;
        }
        let body = h.object(m).map_err(read)?.ok_or("missing native obstacle body")?;
        if allow_bodies && h.object_type(m).map_err(read)? == Some(ObjectType::Biped)
            && body.damage_flags(m).map_err(read)? & guest_layout::object::DEPLETED != 0
        {
            continue;
        }
        let centre = body.bound_center(m).map_err(read)?;
        let radius = body.bound_radius(m).map_err(read)?;
        if !radius.is_finite() || radius < 0. || !centre.iter().all(|v| v.is_finite()) {
            return Err("unreadable native obstacle bounds".into());
        }
        let [x, y, z] = point;
        let closest = [x, y, centre[2].clamp(z, z + height)];
        if distance2(centre, closest) <= (radius + 0.55).powi(2) {
            #[cfg(feature = "rules")]
            if kind == Some(ObjectType::Scenery) && carrier::visual(m, id.raw()) {
                continue;
            }
            return Ok(Some(id.raw()));
        }
    }
    Ok(None)
}

impl Job {
    fn binding(&self) -> Result<agent::hot::region::Walk, String> {
        let w = agent::hot::region::walk(self.region.map_epoch, self.site)
            .ok_or("missing native crossing on the live region")?;
        if !self.intent.matches_walk(self.site, &w) {
            return Err("native crossing generation or floor changed".into());
        }
        Ok(w)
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
        self.roster()
            .sample(m, self.intent, self.site, self.home, self.defenders)
    }
}

fn sample_members(
    m: &dyn GuestMemory,
    members: &mut [Member],
    intent: Intent,
    first: bool,
) -> Result<(), String> {
    // Keep the last complete roster if any observation fails.
    let mut next = members.to_vec();
    let rows = checked_rows(m, &next, None)?;
    for (i, member) in next.iter_mut().enumerate() {
        let row = rows.iter().find(|a| member.same_pair(a));
        if let Some(a) = row {
            if first && !member.owns(a) {
                return Err("native squad changed during placement".into());
            }
            member.rider_squad = (!member.owns(a)).then_some(a.squad);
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
        let at = intent.post(i);
        if !member.position.iter().all(|v| v.is_finite())
            || first && (!member.alive || distance2(at, member.position) > 1.0)
        {
            return Err(format!(
                "native slot {} did not settle on its start",
                member.slot
            ));
        }
    }
    if first && next.iter().enumerate().any(|(i, a)| {
        next[..i].iter().any(|b| distance2(a.position, b.position) < 2.25)
    }) {
        return Err("native actors settled too close together".into());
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

#[derive(Clone, Copy, PartialEq)]
enum Work {
    Place,
    Orders,
    #[cfg(feature = "rules")]
    FinishFlag,
    Erase,
}

struct Ticket {
    call: PendingCall,
    work: Work,
}

pub(super) struct Native {
    // Local driver and last tick of deliberate travel toward the mainland.
    homeward: Option<(u32, u64)>,
    #[cfg(feature = "rules")]
    traffic: convoy::Control,
    job: Job,
    #[cfg(feature = "rules")]
    squads: orders::Squads,
    #[cfg(feature = "rules")]
    reinforcement: reinforcement::Response,
    pending: Option<Ticket>,
    pub retirement: Retirement,
    pub activated: bool,
    pub failure: Option<String>,
}

impl Native {
    pub fn pursue(&mut self) {
        #[cfg(feature = "rules")]
        self.squads.pursue();
        #[cfg(feature = "rules")]
        self.reinforcement.pursue();
    }

    pub fn completed(&mut self) {
        #[cfg(feature = "rules")]
        self.job.completed.store(true, Ordering::Release);
    }

    pub fn home(&self) -> u8 {
        self.job.home
    }

    pub fn officer(&self) -> Option<Point> {
        self.job.roster().officer()
    }

    pub fn stores_alive(&self) -> usize {
        self.job.roster().stores_alive()
    }

    #[cfg(not(feature = "rules"))]
    pub fn flag(&self, _: &dyn GuestMemory) -> Result<Option<(Option<u8>, Point)>, String> {
        Ok(None)
    }

    #[cfg(not(feature = "rules"))]
    pub fn finish_flag(&mut self, _: &Shared) -> Result<(), String> {
        Ok(())
    }

    pub fn marine_alive(&self) -> bool {
        self.job.roster().members.iter().any(|m| m.alive && !m.opposed_to_player)
    }

    #[cfg(feature = "rules")]
    pub fn defense(&self) -> Option<(Point, Vec<(usize, Point)>, u8)> {
        if !self.activated || self.failure.is_some() || self.job.cancelled.load(Ordering::Acquire) {
            return None;
        }
        self.job.roster().defense(self.job.defenders)
    }

    pub fn assigned(&self) -> u8 {
        garrison(self.job.defenders)
    }

    #[cfg(feature = "rules")]
    pub fn contest(&self, control: &mut activity::Contest, at: Point) -> bool {
        let roster = self.job.roster();
        control.sample(at, roster.members.iter().enumerate().filter_map(|(i, m)| {
            (m.opposed_to_player && !in_transit(self.job.defenders, i))
                .then_some((i, m.alive, m.position))
        }))
    }

    pub fn defenders(&self) -> Vec<Point> {
        self.job
            .roster()
            .members
            .iter()
            .enumerate()
            .filter(|(i,m)| m.alive && m.opposed_to_player && !in_transit(self.job.defenders,*i))
            .map(|(_,m)| m.position)
            .collect()
    }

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
            yard: p.yard,
            site: intent.site_for(p.index)?,
            defenders: p.squad_size,
            home,
            cancelled: Arc::default(),
            #[cfg(feature = "rules")]
            completed: Arc::default(),
            owned: Arc::new(Mutex::new(Roster {
                #[cfg(feature = "rules")]
                convoy: convoy::Traffic::new(&p.convoy),
                #[cfg(feature = "rules")]
                bastion: bastion::Station::new(p.outpost),
                #[cfg(feature = "rules")]
                flag: flag::Flag::planned(p, home),
                ..Default::default()
            })),
            #[cfg(feature = "rules")]
            reward_room: p.reward_room,
            #[cfg(feature = "rules")]
            island_camp: p.island_camp,
        };
        job.binding().map_err(unavailable)?;
        let pending = Self::queue(calls, job.clone(), Work::Place).map_err(unavailable)?;
        Ok(Self {
            job,
            homeward: None,
            #[cfg(feature = "rules")]
            traffic: convoy::Control::default(),
            #[cfg(feature = "rules")]
            squads: orders::Squads::new(p.squad_size, p.activity == Some(super::activity::Activity::Protect)),
            #[cfg(feature = "rules")]
            reinforcement: reinforcement::Response::new(p),
            pending: Some(pending),
            retirement: Retirement::Open,
            activated: false,
            failure: None,
        })
    }

    fn queue(calls: &Shared, job: Job, work: Work) -> Result<Ticket, String> {
        let call = calls::submit_incursion(calls, move |cx: Cx, scratch| {
            let job = job.clone();
            async move {
                #[cfg(feature = "rules")]
                {
                    let result = match work {
                        Work::Erase => job.erase(&cx).await,
                        Work::Place => job.place(&cx, scratch).await,
                        Work::Orders => job.order(&cx, scratch).await,
                        Work::FinishFlag => job.erase_flag(&cx).await,
                    };
                    result
                        .map(|_| Value::Null)
                        .map_err(|e| unavailable(e.to_string()))
                }
                #[cfg(not(feature = "rules"))]
                {
                    let _ = (cx, scratch, job, work);
                    Err(unavailable("game rules runtime unavailable"))
                }
            }
        })?;
        Ok(Ticket { call, work })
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
    pub fn advance(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        #[cfg(not(feature = "rules"))]
        let _ = tick;
        if !matches!(self.retirement, Retirement::Open) {
            return Ok(());
        }
        let mut placed = false;
        if let Some(ticket) = &self.pending {
            let Some(result) = ticket.call.outcome() else {
                return Ok(());
            };
            let work = ticket.work;
            self.pending = None;
            if work == Work::Erase {
                result.map_err(|e| e.message)?;
                for member in &mut self.job.roster().members {
                    member.alive = false;
                }
                #[cfg(feature = "rules")]
                {
                    let mut roster = self.job.roster();
                    let Roster { reserve, beach, .. } = &mut *roster;
                    for member in reserve.members.iter_mut().chain(&mut beach.members) {
                        member.alive = false;
                    }
                }
                self.retirement = Retirement::Confirmed;
                return Ok(());
            }
            if let Err(e) = result
                && !self.job.cancelled.load(Ordering::Acquire)
            {
                return Err(e.message);
            }
            placed = work == Work::Place;
        }
        if self.job.cancelled.load(Ordering::Acquire) {
            #[cfg(feature = "rules")]
            if !self.traffic.drain(&self.job) || !self.squads.drain() || !self.reinforcement.drain(m, &self.job, calls, tick)? {
                return Ok(());
            }
            if self.job.roster().attempted.is_empty() {
                self.retirement = Retirement::Confirmed;
            } else {
                self.pending = Some(Self::queue(calls, self.job.clone(), Work::Erase)?);
            }
            return Ok(());
        }
        self.job.authorize(m, false)?;
        #[cfg(feature = "rules")]
        runtime::active(m)?;
        self.job.sample(m)?;
        // Freeze the verified placement before any order can move a member.
        // Stop drains the order call before attempting guarded cleanup.
        if placed {
            self.pending = Some(Self::queue(calls, self.job.clone(), Work::Orders)?);
            return Ok(());
        }
        self.activated = true;
        #[cfg(feature = "rules")]
        self.squads.advance(m, &self.job, calls, tick);
        #[cfg(feature = "rules")]
        self.traffic.advance(m, &self.job, calls, tick);
        #[cfg(feature = "rules")]
        self.reinforcement.advance(m, &self.job, calls, tick)?;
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
        #[cfg(feature = "rules")]
        let beach = &roster.beach;
        #[cfg(not(feature = "rules"))]
        let beach = Value::Null;
        #[cfg(feature = "rules")]
        let camp = &roster.camp;
        #[cfg(not(feature = "rules"))]
        let camp = Value::Null;
        #[cfg(feature = "rules")]
        let squads = self.squads.view(self.job.defenders, &roster);
        #[cfg(feature = "rules")]
        let convoy = &roster.convoy;
        #[cfg(not(feature = "rules"))]
        let convoy = Value::Null;
        #[cfg(feature = "rules")]
        let outpost = &roster.bastion;
        #[cfg(not(feature = "rules"))]
        let outpost = Value::Null;
        #[cfg(not(feature = "rules"))]
        let squads = Value::Null;
        #[cfg(feature = "rules")]
        let flyover = self.reinforcement.flight.view();
        #[cfg(feature = "rules")]
        let reinforcement = self.reinforcement.view(&roster.reserve);
        #[cfg(not(feature = "rules"))]
        let reinforcement = Value::Null;
        #[cfg(not(feature = "rules"))]
        let flyover = Value::Null;
        #[cfg(feature = "rules")]
        let pickups = &roster.pickups;
        #[cfg(not(feature = "rules"))]
        let pickups = Value::Null;
        #[cfg(feature = "rules")]
        let flag = &roster.flag;
        #[cfg(not(feature = "rules"))]
        let flag = Value::Null;
        json!({"phase":phase,"site":self.job.site,"commit":self.commit(),"generation":self.job.intent.generation,
            "flyover":flyover,"reinforcement":reinforcement,"pickups":pickups,"flag":flag,"beach":beach,"camp":camp,
            "placement":roster.placement.as_ref(),"squads":squads,"convoy":convoy,"outpost":outpost,
            "mobile":false,"area_orders":self.activated,"actors":members,"retired":self.retired(),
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
            "native":{"commit":4,"generation":1,"start":[287.,y,4.051],"deck":[338,y,7.5]},
            "yard":[320,0,4],"deck":[340,y,7.5],"exit":[480,0,4],
            "target":"yard","objective":"deck",
            "to_deck":[[320,0,4],[300,y*0.4,4],[286,y,4],[292,y,4],[328,y,7.5],[340,y,7.5]]
        }))
        .unwrap()
    }

    fn environment_plan(index: u32, site: u8, offset: i32) -> Plan {
        let route = environment::route(site, offset).unwrap();
        let (turn, floor, rise) = profile(offset).unwrap();
        let origin = 224. + 256. * f32::from(site - 1);
        let foot = origin + turn;
        let y = offset as f32;
        let mut p = plan();
        p.index = index;
        p.yard = route.outbound[0];
        p.deck = [foot + 54., y, floor + rise];
        p.to_deck = route.outbound;
        p.exit = [origin + if site == 4 { 212. } else { 256. }, 0., 4.];
        let intent = p.native.as_mut().unwrap();
        intent.site = (index > 4).then_some(site);
        intent.start = [foot + 1., y, floor];
        intent.deck = [foot + 52., y, floor + rise];
        p
    }

    #[test]
    fn outpost_requires_the_station_bank_and_a_tight_supply_pair() {
        let deck = [404., -56., 11.];
        let mut outpost = Outpost {
            lookout: Some([326., -29., 6.]),
            supply: Some([[375., -36., 4.], [377., -37., 4.1]]),
        };
        assert!(outpost.valid(deck));
        assert!(!outpost.valid([404., 56., 11.]));
        outpost.lookout = Some([400., -29., 6.]);
        assert!(!outpost.valid(deck));
        outpost.lookout = None;
        outpost.supply.as_mut().unwrap()[1][2] = 5.;
        assert!(!outpost.valid(deck));
    }

    #[test]
    fn a_sniper_replaces_only_the_upper_corner_guard() {
        let normal = Roster::default();
        let sniper = Roster { sniper: true, ..Default::default() };
        for i in 0..=MAX_DEFENDERS {
            if i == 10 {
                assert_eq!(agent::hot::region::defender_surface(i-1), 3);
                assert_eq!(normal.post_class(i), 3);
                assert_eq!(sniper.post_class(i), 4);
            } else {
                assert_eq!(sniper.post_class(i), normal.post_class(i));
            }
        }
    }

    #[test]
    #[cfg(feature = "rules")]
    fn convoy_needs_a_full_local_drive_and_transit_roster() {
        let mut p = environment_plan(1, 1, 62);
        p.squad_size = 10;
        p.convoy = (0..29).map(|i| [408. - 4. * i as f32, 0., 4.]).collect();
        assert!(check_drive(&p).is_ok());
        p.squad_size = 6;
        assert!(check_drive(&p).is_err());
        p.squad_size = 10;
        p.convoy[8][1] = -38.;
        assert!(check_drive(&p).is_err());
        p.convoy[8][1] = 0.;
        p.index = 2;
        assert!(check_drive(&p).is_err());
        p.index = 1;
        p.convoy.pop();
        assert!(check_drive(&p).is_err());
    }

    #[test]
    #[cfg(feature = "rules")]
    fn activity_matrix_accepts_each_garrison_and_rejects_mismatched_tasks() {
        use super::super::activity::Activity::*;
        for offset in [48, -48, 56, -56, 62, -62] {
            for size in [6, 10, 11, 12, 13] {
                let mut p = environment_plan(5, 2, offset);
                p.squad_size = size;
                for task in [Hill, Territory, Officer, Stores] {
                    p.activity = Some(task);
                    p.sequence = if task == Territory { Sequence::Either } else { Sequence::Single };
                    p.check().unwrap();
                    p.sequence = if task == Territory { Sequence::Single } else { Sequence::Either };
                    assert!(p.check().is_err());
                }
                p.sequence = Sequence::Single;
                p.squad_size = 5;
                assert!(p.check().is_err());
            }
        }
    }

    #[test]
    fn defenders_are_hostile_to_the_player_and_outside_the_player_protection_team() {
        for home in 0..8 {
            let team = agent_proto::hot::incursion_defender_team(home);
            assert_ne!(team, home);
            assert_ne!(team, 1);
            assert!(team < 8);
        }
    }

    #[test]
    #[cfg(feature = "rules")]
    fn only_a_generated_relay_with_intel_requests_a_flag() {
        let mut p = environment_plan(5, 2, -62);
        p.sequence = Sequence::Relay;
        assert!(flag::Flag::planned(&p, 0).is_none());
        p.intel = environment::route(2, -62).unwrap().intel.last().copied();
        let requested = flag::Flag::planned(&p, 0).unwrap();
        assert_eq!(json!(requested)["position"], json!(p.intel));
        assert_eq!(json!(requested)["team"], 1);
        assert_eq!(json!(flag::Flag::planned(&p, 1))["team"], 0);
        p.sequence = Sequence::Single;
        assert!(flag::Flag::planned(&p, 0).is_none());
        let mut old = plan();
        old.sequence = Sequence::Relay;
        old.intel = Some([346., 26.5, 4.03]);
        assert!(flag::Flag::planned(&old, 0).is_none());
    }

    #[test]
    fn returns_require_a_new_serial_and_an_explicitly_retired_different_site() {
        use Retirement::{Confirmed, Failed, Open};
        let fourth = environment_plan(4, 4, 48);
        let mut fifth = environment_plan(5, 2, -62);
        let sixth = environment_plan(6, 4, 48);
        for p in [&fourth, &fifth, &sixth] {
            p.check().unwrap();
        }
        assert!(fifth.can_return_after(&fourth, true, &Confirmed));
        assert!(sixth.can_return_after(&fifth, true, &Confirmed));
        assert!(!sixth.can_return_after(&fourth, true, &Confirmed));
        assert!(!fifth.can_return_after(&fourth, false, &Confirmed));
        assert!(!fifth.can_return_after(&fourth, true, &Open));
        assert!(!fifth.can_return_after(&fourth, true, &Failed("busy".into())));
        assert!(!environment_plan(5, 4, 48).can_return_after(&fourth, true, &Confirmed));
        assert!(!environment_plan(6, 2, -62).can_return_after(&fifth, true, &Confirmed));
        assert!(!fifth.can_return_after(&environment_plan(3, 3, 56), true, &Confirmed));
        fifth.epoch += 1;
        assert!(!fifth.can_return_after(&fourth, true, &Confirmed));
        // Even when site and terrain commit match, an earlier Stop or
        // deferred reply cannot refer to this visit.
        let commit = sixth.native.unwrap().commit;
        assert!(sixth.matches_receipt(sixth.epoch, 6, Some(commit)));
        assert!(!sixth.matches_receipt(sixth.epoch, 4, Some(commit)));
        assert!(!sixth.matches_receipt(sixth.epoch, 6, Some(commit + 1)));
        assert!(!sixth.matches_receipt(sixth.epoch + 1, 6, Some(commit)));
        assert!(!sixth.matches_receipt(sixth.epoch, 6, None));
    }

    #[test]
    fn return_requires_the_physical_flight_and_its_original_generation() {
        let mut p = environment_plan(5, 2, -62);
        let intent = p.native.unwrap();
        assert_eq!(slots(intent.site_for(5).unwrap()), slots(2));
        assert_ne!(slots(2), slots(1));
        let walk = agent::hot::region::Walk {
            generation: intent.generation,
            index: 2,
            y: -62,
            start: intent.start,
            defender: intent.deck,
            lookout_cache: None,
            beach: None,
            camp: None,
            deck: p.deck,
            crew: [0.; 3],
            below: [0.; 3],
            surfaces: [0; 5],
            sectors: [0; 5],
        };
        assert_ne!(intent.commit, walk.generation);
        assert!(intent.matches_walk(2, &walk));
        assert!(!intent.matches_walk(1, &walk));
        assert!(!intent.matches_walk(
            2,
            &agent::hot::region::Walk {
                generation: intent.commit,
                ..walk
            }
        ));
        for site in [None, Some(0), Some(1), Some(5)] {
            p.native.as_mut().unwrap().site = site;
            assert!(p.check().is_err());
        }
        p.native = None;
        assert!(p.check().is_err());
        let mut first = environment_plan(1, 1, 48);
        first.native.as_mut().unwrap().site = Some(1);
        assert!(first.check().is_err());
        let mut legacy = plan();
        legacy.index = 5;
        legacy.native.as_mut().unwrap().site = Some(1);
        assert!(legacy.check().is_err());
    }

    #[test]
    fn environment_starts_require_the_exact_flight_and_relay_guide() {
        for index in 1..=4 {
            for offset in [-62, -56, -48, 48, 56, 62] {
                let route = environment::route(index, offset).unwrap();
                let mut p = environment_plan(u32::from(index), index, offset);
                p.check().unwrap();
                assert_eq!(Objective::turn(&p, Some(p.yard)), None);
                p.guide_walk = Some(p.to_deck.clone());
                assert!(p.check().is_err());
                p.guide_walk = None;
                p.sequence = Sequence::Either;
                p.check().unwrap();
                p.sequence = Sequence::Relay;
                p.intel = route.intel.last().copied();
                assert!(p.check().is_err());
                p.guide_walk = Some(route.intel.clone());
                p.check().unwrap();
                assert_eq!(
                    Objective::turn(&p, Some(p.yard)),
                    Some(("Stores", route.intel[1]))
                );
                assert_eq!(Objective::turn(&p, p.intel), None);
                p.intel.as_mut().unwrap()[2] += 1.;
                assert!(p.check().is_err());
                p.intel = route.intel.last().copied();
                p.guide_walk.as_mut().unwrap().remove(1);
                assert!(p.check().is_err());
                p.guide_walk = Some(route.intel);
                let first_turn = p.to_deck[1];
                p.to_deck[1][0] += 1.;
                assert!(p.check().is_err());
                p.to_deck[1] = first_turn;
                p.check().unwrap();
                p.native.as_mut().unwrap().deck[1] += 0.01;
                assert!(p.check().is_err());
            }
        }
    }

    #[cfg(feature = "rules")]
    #[test]
    fn optional_island_guidance_keeps_the_road_free_and_rewards_only_delivery() {
        island_relay(4);
        island_relay(6);
    }

    #[cfg(feature = "rules")]
    fn island_relay(index: u32) {
        let mut p = environment_plan(index, 4, -56);
        let route = environment::route(4, -56).unwrap();
        p.intel = route.intel.last().copied();
        p.guide_walk = Some(route.intel);
        p.sequence = Sequence::Relay;
        p.check().unwrap();
        let mut e = Encounter::new(p, 0, 0);
        let road = [e.plan.yard[0], 0., 4.];
        for count in 0..=3 {
            let enemies = vec![e.plan.deck; count];
            let hud = e.objective.native_guidance(&e.plan, Some(road), &enemies);
            assert!(hud.text.starts_with("Optional"));
            let marker = hud.targets[0].unwrap();
            assert_eq!((marker.label, marker.at), ("Pier", e.plan.yard));
        }
        let intel = e.plan.intel.unwrap();
        assert_eq!(
            e.objective
                .advance_native(&e.plan, Some((1, intel)), &[], || unreachable!())
                .unwrap(),
            Some(Zone::Deck)
        );
        assert!(e.view()["reward"].is_null());
        let hud = e.objective.native_guidance(&e.plan, Some(intel), &[]);
        assert_eq!(hud.text, "Optional - Deliver the intel");
        assert_eq!(hud.targets[0].unwrap().at, e.plan.yard);
        e.objective
            .advance_native(&e.plan, Some((1, e.plan.yard)), &[], || Ok(()))
            .unwrap();
        e.advise(1, false, true, true, true);
        assert_eq!(json!(e.advice)["event"], "site_complete");
        assert_eq!(e.view()["reward"], "overshield");
        let hud = e.objective.native_guidance(&e.plan, Some(e.plan.yard), &[]);
        assert_eq!(hud.targets, [None; 2]);
    }

    #[test]
    fn dispatch_guidance_stays_off_the_original_ramp() {
        let mut p = plan();
        let foot = [329.15, 3., 4.];
        let crest = [329.15, 19.35, 7.5];
        p.guide_walk = Some(vec![p.yard, foot, crest, [329.15, 23., 7.5], p.deck]);
        p.check().unwrap();
        assert_eq!(Objective::turn(&p, Some(p.yard)), Some(("Ramp", foot)));
        assert_eq!(Objective::turn(&p, Some([329.15, 0., 4.])), Some(("Ramp", foot)));
        assert_eq!(Objective::turn(&p, Some(foot)), Some(("Ramp", crest)));
        assert_eq!(Objective::turn(&p, Some([330., 3., 4.])), Some(("Ramp", crest)));
        assert_eq!(Objective::turn(&p, Some([310., 23., 5.75])), None);
        assert_eq!(Objective::turn(&p, Some(p.deck)), None);
        p.sequence = Sequence::Either;
        assert!(p.check().is_err());
        p.sequence = Sequence::Single;
        p.guide_walk.as_mut().unwrap()[2][2] = 4.;
        assert!(p.check().is_err());
        p.guide_walk = None;
        p.check().unwrap();
        assert_eq!(Objective::turn(&p, Some(p.yard)), None);
    }

    #[test]
    fn relay_guidance_turns_at_the_door_and_between_bulkheads() {
        let mut p = plan();
        let intel = [346., 26.5, 4.03];
        p.sequence = Sequence::Relay;
        p.intel = Some(intel);
        let walk = vec![
            p.yard,
            [335.4, 3., 4.],
            [335.4, 15.5, 4.03],
            [335.4, 23., 4.03],
            [337., 23., 4.03],
            [337., 27.2, 4.03],
            [341., 27.2, 4.03],
            [341., 25.4, 4.03],
            [346., 25.4, 4.03],
            intel,
        ];
        p.guide_walk = Some(walk.clone());
        p.check().unwrap();
        for pair in walk[..walk.len() - 1].windows(2) {
            assert_eq!(
                Objective::turn(&p, Some(pair[0])),
                Some(("Stores", pair[1]))
            );
        }
        assert_eq!(Objective::turn(&p, Some(intel)), None);
        assert_eq!(Objective::turn(&p, Some(p.deck)), None);
        p.guide_walk.as_mut().unwrap().remove(6);
        assert!(p.check().is_err());
        p.guide_walk = Some(walk);
        p.intel = None;
        assert!(p.check().is_err());
    }

    #[test]
    fn relay_binds_the_pickup_to_the_stores_floor() {
        let mut p = plan();
        p.intel = Some([346., 26.5, 4.03]);
        assert!(p.check().is_err());
        p.sequence = Sequence::Relay;
        p.check().unwrap();
        p.intel = Some(p.deck);
        assert!(p.check().is_err());
        p.intel = None;
        p.reward_room = true;
        p.check().unwrap();
        p.native = None;
        assert!(p.check().is_err());
    }

    #[test]
    fn an_island_camp_needs_native_crews_on_an_island_visit() {
        let mut p = environment_plan(2, 2, -62);
        p.island_camp = true;
        assert!(p.check().is_err());
        let mut p = environment_plan(2, 2, -56);
        p.check().unwrap();
        p.island_camp = true;
        p.check().unwrap();
        p.native = None;
        assert!(p.check().is_err());
    }

    #[test]
    fn flyover_defaults_off_and_needs_native_authority_and_a_direction() {
        let mut p = plan();
        assert_eq!(p.flyover, 0);
        for dir in [-1, 0, 1] {
            p.flyover = dir;
            p.check().unwrap();
        }
        p.flyover_role = Some(FlyoverRole::None);
        assert!(p.check().is_err());
        p.flyover = 0;
        p.check().unwrap();
        p.flyover_role = Some(FlyoverRole::Support);
        assert!(p.check().is_err());
        p.flyover = -1;
        p.check().unwrap();
        p.flyover = 2;
        assert!(p.check().is_err());
        p.flyover = -1;
        p.native = None;
        assert!(p.check().is_err());
    }

    #[test]
    fn native_starts_are_bound_to_the_actual_slot_and_upper_floor_without_bot_seats() {
        let p = plan();
        p.check().unwrap();
        assert!(Encounter::new(p, 1, 1).pilot.is_none());
        assert_eq!(
            (1..=2).flat_map(slots).collect::<Vec<_>>(),
            (0..28).collect::<Vec<_>>()
        );
        assert_eq!(slots(3), slots(1));
        assert_eq!(slots(4), slots(2));
        for count in 1..=13 {
            let mut p = plan();
            p.squad_size = count;
            p.check().unwrap();
        }
        for change in [
            (|p: &mut Plan| p.index = 2) as fn(&mut Plan),
            |p| p.native.as_mut().unwrap().deck[2] = 4.,
            |p| p.native.as_mut().unwrap().deck = p.deck,
            |p| p.native.as_mut().unwrap().start = [323.5, 23., 7.0625],
            |p| p.native.as_mut().unwrap().formation = FORMATIONS,
            |p| p.native.as_mut().unwrap().generation = 0,
            |p| p.native.as_mut().unwrap().commit = 0,
            |p| p.native.as_mut().unwrap().start[1] = -23.,
            |p| p.to_deck.clear(),
            |p| p.squad_size = 0,
            |p| p.squad_size = 14,
            |p| p.arrivals.push([1.; 3]),
            |p| p.traversal = false,
        ] {
            let mut p = plan();
            change(&mut p);
            assert!(p.check().is_err());
        }
    }

    pub(super) fn member() -> Member {
        Member {
            role: "crew",
            slot: 0,
            squad: 7,
            rider_squad: None,
            driver_of: None,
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
        active_roster::<2>()
    }

    fn active_roster<const N: usize>() -> (FakeGuest, Datums<Actor>, Datums<Header>, [Member; N]) {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x1_0000, 16);
        let units = fake::datums::<Header>(&mut m, 0x2_0000, 16);
        m.put_u32(global::ACTORS.base, pool.array.addr)
            .put_u32(global::OBJECTS.base, units.array.addr);
        let intent = plan().native.unwrap();
        let mut roster: [Member; N] = std::array::from_fn(|i| {
            let team = if i == 0 { 0 } else { 2 };
            let (id, actor) = fake::push(&mut m, &pool);
            let (handle, header) = fake::push(&mut m, &units);
            let body = Object::at(0x3_0000 + i as u32 * 0x1000);
            m.map(body.addr, Unit::SIZE);
            header.set_body(&mut m, body.addr).unwrap();
            actor.set_unit(&mut m, Some(handle)).unwrap();
            actor.set_squad(&mut m, 7 + i as u32).unwrap();
            actor.set_team(&mut m, i16::from(team)).unwrap();
            actor
                .set_character(
                    &mut m,
                    Some(DatumHandle(0x9000_0001 + u32::from(class_row(i)))),
                )
                .unwrap();
            let unit = body.as_unit();
            unit.set(&mut m, Unit::ACTOR, Datum(id.raw())).unwrap();
            unit.set(&mut m, Unit::PLAYER, Datum::NONE).unwrap();
            unit.set(&mut m, Unit::TEAM, i16::from(team)).unwrap();
            body.set(&mut m, Object::PARENT, Datum::NONE).unwrap();
            body.set(&mut m, Object::POSITION, intent.post(i))
                .unwrap();
            Member {
                actor: id.raw(),
                unit: handle.raw(),
                squad: 7 + i as u16,
                role: if i == 0 { "crew" } else { "defender" },
                slot: i as u8,
                team,
                opposed_to_player: i != 0,
                class_row: class_row(i),
                character: 1 + class_row(i),
                ..member()
            }
        });
        sample_members(&m, &mut roster, intent, true).unwrap();
        (m, pool, units, roster)
    }

    #[test]
    #[cfg(feature = "rules")]
    fn defense_requires_the_original_marine_and_tracks_only_settled_strike_posts() {
        let intent = plan().native.unwrap();
        for count in [11u8, 12, 13] {
            let (mut m, _, _, members) = active_roster::<14>();
            let members = members[..=usize::from(count)].to_vec();
            let mut r = Roster {
                attempted: members.iter().map(|a| (a.slot, a.squad)).collect(),
                members,
                ..Default::default()
            };
            assert!(r.defense(count).is_none());
            r.sample(&m, intent, 1, 0, count).unwrap();
            if count == 11 {
                assert!(r.defense(count).is_none());
                continue;
            }
            // A passing driver and a live reinforcement cannot pad the group.
            r.members[4].driver_of = Some(42);
            r.reserve.members.push(r.members[11].clone());
            let marine = [289., 23., 4.];
            Object::at(0x3_0000).set(&mut m, Object::POSITION, marine).unwrap();
            Object::at(0x3_b000).set(&mut m, Object::POSITION, [293., 23., 4.2]).unwrap();
            r.sample(&m, intent, 1, 0, count).unwrap();
            let mut living = vec![(11, [293., 23., 4.2]), (12, intent.post(12))];
            if count == 13 {
                living.push((13, intent.post(13)));
            }
            assert_eq!(r.defense(count), Some((marine, living, count - 10)));
            let mut lost = r.clone();
            lost.members.pop();
            assert!(lost.defense(count).is_none());
            let mut stale = r.clone();
            stale.members[0].actor ^= 1 << 16;
            assert!(stale.defense(count).is_none());
            for i in 11..=count {
                Object::at(0x3_0000 + u32::from(i) * 0x1000)
                    .set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
                    .unwrap();
            }
            r.sample(&m, intent, 1, 0, count).unwrap();
            assert_eq!(r.defense(count), Some((marine, Vec::new(), count - 10)));
            Object::at(0x3_0000).set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED).unwrap();
            r.sample(&m, intent, 1, 0, count).unwrap();
            assert!(r.defense(count).is_none());
        }
    }

    #[test]
    fn officer_and_stores_track_verified_roles_even_after_they_move() {
        let (m, _, _, members) = active_roster::<14>();
        let mut roster = Roster {
            attempted: members.iter().map(|a| (a.slot, a.squad)).collect(),
            members: members.to_vec(),
            ..Default::default()
        };
        assert_eq!(roster.officer(), None);
        assert_eq!(roster.stores_alive(), 0);
        roster.sample(&m, plan().native.unwrap(), 1, 0, 13).unwrap();
        assert_eq!(roster.officer(), Some(members[1].position));
        assert_eq!(roster.stores_alive(), 3);
        roster.members[1].position = members[5].position;
        roster.members[5].position = members[1].position;
        assert_eq!(roster.officer(), Some(members[5].position));
        roster.members[1].alive = false;
        assert_eq!(roster.officer(), None);
        assert_eq!(roster.stores_alive(), 3);
        roster.members[5].alive = false;
        assert_eq!(roster.stores_alive(), 2);
    }

    #[test]
    fn all_three_groups_must_settle_including_stores_below_dispatch() {
        let (m, _, _, members) = active_roster::<14>();
        let intent = plan().native.unwrap();
        let mut roster = Roster {
            attempted: members.iter().map(|a| (a.slot, a.squad)).collect(),
            members: members.to_vec(),
            ..Default::default()
        };
        assert_eq!(members.each_ref().map(|a| a.class_row), [1, 2, 3, 3, 3, 2, 3, 3, 2, 3, 3, 3, 3, 3]);
        assert_eq!(intent.post(7), [340., 23., 4.03]);
        assert!(intent.post(13)[2] < intent.post(8)[2]);
        assert!(intent.post(13)[2] > intent.start[2]);
        roster.sample(&m, intent, 1, 0, 13).unwrap();
        assert_eq!(roster.placement.as_ref().unwrap().len(), 14);
        roster.members[8].character = members[13].character;
        assert!(roster.verify_placement(1, 0, 13).is_err());
    }

    #[test]
    fn every_defender_must_settle_at_its_own_landing_post() {
        let (mut m, _, _, members) = active_roster::<4>();
        let intent = plan().native.unwrap();
        let mut roster = Roster {
            attempted: members.iter().map(|a| (a.slot, a.squad)).collect(),
            members: members.to_vec(),
            ..Default::default()
        };
        assert!(distance2(intent.post(1), plan().deck) < CAPTURE_RADIUS.powi(2));
        assert_eq!(intent.post(2), [335., 23., 7.5]);
        assert_eq!(intent.post(3), [332., 23., 7.5]);
        assert!(roster.verify_placement(1, 0, 2).is_err());
        roster.members[3].actor = members[2].actor ^ 0x10000;
        assert!(roster.verify_placement(1, 0, 3).is_err());
        roster.members[3] = members[3].clone();
        let last = Object::at(0x3_3000);
        last.set(&mut m, Object::POSITION, intent.post(2)).unwrap();
        assert!(roster.sample(&m, intent, 1, 0, 3).is_err());
        assert!(roster.placement.is_none());
        // Both within one unit of their assigned posts, but crowded together.
        let middle = Object::at(0x3_2000);
        middle.set(&mut m, Object::POSITION, [334., 23., 7.5]).unwrap();
        last.set(&mut m, Object::POSITION, [333., 23., 7.5]).unwrap();
        assert!(roster.sample(&m, intent, 1, 0, 3).is_err());
        assert!(roster.placement.is_none());
        middle.set(&mut m, Object::POSITION, intent.post(2)).unwrap();
        last.set(&mut m, Object::POSITION, intent.post(3)).unwrap();
        roster.sample(&m, intent, 1, 0, 3).unwrap();
        assert_eq!(roster.placement.as_ref().unwrap().len(), 4);
        last.as_unit().set(&mut m, Unit::TEAM, 0).unwrap();
        assert!(roster.sample(&m, intent, 1, 0, 3).is_err());
    }

    #[test]
    fn a_vehicle_can_block_only_the_later_landing_post() {
        let (mut m, _, units, _) = active_pair();
        let intent = plan().native.unwrap();
        let (_, header) = fake::push(&mut m, &units);
        let car = Object::at(0x4_0000);
        m.map(car.addr, Unit::SIZE);
        header.set_body(&mut m, car.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        car.set(&mut m, Object::BOUND_CENTER, intent.post(3)).unwrap();
        car.set(&mut m, Object::BOUND_RADIUS, 1.5).unwrap();
        clear_post(&m, intent.post(2)).unwrap();
        assert!(clear_post(&m, intent.post(3)).is_err());
    }

    #[test]
    fn placement_requires_distinct_identities_in_the_two_attempted_slots() {
        let (_, _, _, pair) = active_pair();
        let mut roster = Roster {
            attempted: vec![(0, 7), (1, 8)],
            members: pair.to_vec(),
            ..Default::default()
        };
        roster.verify_placement(1, 0, 1).unwrap();
        roster.members[1].team = 1;
        assert!(roster.verify_placement(1, 0, 1).is_err());
        roster.members[1] = pair[1].clone();
        roster.members[1].character = pair[0].character;
        assert!(roster.verify_placement(1, 0, 1).is_err());
        roster.members[1] = pair[1].clone();
        roster.members[1].class_row = 0;
        assert!(roster.verify_placement(1, 0, 1).is_err());
        roster.members[1] = pair[1].clone();
        assert!(roster.verify_placement(2, 0, 1).is_err());
        assert!(roster.verify_placement(1, 1, 1).is_err());
        roster.members[1].actor = pair[0].actor;
        assert!(roster.verify_placement(1, 0, 1).is_err());
        roster.members[1] = pair[1].clone();
        roster.members[1].unit = pair[0].unit;
        assert!(roster.verify_placement(1, 0, 1).is_err());
        roster.members[1] = pair[1].clone();
        roster.attempted.pop();
        assert!(roster.verify_placement(1, 0, 1).is_err());
    }

    #[test]
    fn placement_is_recorded_only_after_settling_and_survives_movement_and_loss() {
        let (mut m, _, _, pair) = active_pair();
        let intent = plan().native.unwrap();
        let mut roster = Roster {
            attempted: vec![(0, 7), (1, 8)],
            members: pair.to_vec(),
            ..Default::default()
        };
        let crew = Object::at(0x3_0000);
        let mut moved = intent.start;
        moved[0] += 2.;
        crew.set(&mut m, Object::POSITION, moved).unwrap();
        assert!(roster.sample(&m, intent, 1, 0, 1).is_err());
        assert!(roster.placement.is_none());
        crew.set(&mut m, Object::POSITION, intent.start).unwrap();
        roster.sample(&m, intent, 1, 0, 1).unwrap();
        crew.set(&mut m, Object::POSITION, moved).unwrap();
        Object::at(0x3_1000)
            .set(&mut m, Object::DAMAGE_FLAGS, object::DEPLETED)
            .unwrap();
        roster.sample(&m, intent, 1, 0, 1).unwrap();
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
        other.set(&mut m, Unit::TEAM, i16::from(roster[1].team)).unwrap();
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
    fn a_convoy_transfer_requires_the_exact_vehicle_and_keeps_the_placement_identity() {
        let (mut m, pool, units, mut roster) = active_roster::<10>();
        let intent = plan().native.unwrap();
        let actor = pool.get(&m, DatumHandle(roster[8].actor)).unwrap().unwrap();
        let driver = Object::at(0x3_8000);
        let (parent, header) = fake::push(&mut m, &units);
        let vehicle = Object::at(0x4_0000);
        m.map(vehicle.addr, Unit::SIZE);
        header.set_body(&mut m, vehicle.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        actor.set_squad(&mut m, 23).unwrap();
        driver.set(&mut m, Object::PARENT, Datum(parent.raw())).unwrap();
        driver.as_unit().set(&mut m, Unit::SEAT, 0).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        roster[8].driver_of = Some(parent.raw() ^ 0x10000);
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        roster[8].driver_of = Some(parent.raw());
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert_eq!(roster[8].role, "defender");
        assert_eq!(roster[8].squad, 15);
        assert_eq!(roster[8].rider_squad, Some(23));
        assert!(owned_slot(&m, 23, &roster).is_err());
    }

    #[test]
    fn a_verified_crew_transfer_survives_dismount_without_owning_the_vehicle_squad() {
        let (mut m, pool, units, mut roster) = active_pair();
        let intent = plan().native.unwrap();
        let actor = pool.get(&m, DatumHandle(roster[0].actor)).unwrap().unwrap();
        let rider = Object::at(0x3_0000);
        let (parent, header) = fake::push(&mut m, &units);
        let vehicle = Object::at(0x4_0000);
        m.map(vehicle.addr, Unit::SIZE);
        header.set_body(&mut m, vehicle.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        actor.set_squad(&mut m, 23).unwrap();
        rider.set(&mut m, Object::PARENT, Datum(parent.raw())).unwrap();
        rider.set(&mut m, Object::BOUND_CENTER, [19., 2., 4.]).unwrap();
        rider.as_unit().set(&mut m, Unit::SEAT, -1).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(owned_slot(&m, 7, &roster).is_err());
        rider.as_unit().set(&mut m, Unit::SEAT, 1).unwrap();
        assert!(!owned_slot(&m, 7, &roster).unwrap());
        assert!(sample_members(&m, &mut roster, intent, true).is_err());
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert_eq!(roster[0].position, [19., 2., 4.]);
        assert_eq!(roster[0].squad, 7);
        assert_eq!(roster[0].rider_squad, Some(23));
        assert!(owned_slot(&m, 23, &roster).is_err());
        rider.set(&mut m, Object::PARENT, Datum::NONE).unwrap();
        rider.as_unit().set(&mut m, Unit::SEAT, -1).unwrap();
        sample_members(&m, &mut roster, intent, false).unwrap();
        assert!(roster[0].alive);
        assert!(!owned_slot(&m, 7, &roster).unwrap());
        actor.set_squad(&mut m, 24).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        actor.set_squad(&mut m, 23).unwrap();
        rider.as_unit().set(&mut m, Unit::TEAM, 1).unwrap();
        assert!(owned_slot(&m, 7, &roster).is_err());
        rider.as_unit().set(&mut m, Unit::TEAM, 0).unwrap();
        let (_, extra) = fake::push(&mut m, &pool);
        extra.set_squad(&mut m, 7).unwrap();
        extra.set_unit(&mut m, None).unwrap();
        assert!(sample_members(&m, &mut roster, intent, false).is_err());
        assert!(owned_slot(&m, 7, &roster).is_err());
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
