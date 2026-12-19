//! One optional unpiloted crossing using the ship flight runtime. The
//! Director chooses a role, variant and sign. Only the host picks a tag and path.
use super::*;
use crate::{
    firefight::ship::{self, ShipPut},
    rules::world::vehicles::Flights,
};
use guest_layout::{DatumHandle, entry::GuestCall, object::DEPLETED, tags::GroupTag, view::Tags};

mod fighter;

const TICKS: u32 = 300;
const MARGIN: f32 = 12.;
const ARRIVAL_TICKS: u32 = 48;
const ARRIVAL_RUN: f32 = 36.;
// Distance between the two spaces on the opening pad.
pub(super) const BAY_SPACING: f32 = 3.5;

use super::super::ford::air::{
    Craft as Aircraft,
    live::{HOVER, Route, Stage},
};

/// The starter delivery precedes the first encounter. Both owners must
/// authorize each queued write, including removal after cancellation.
pub(super) trait FlightOwner: Clone + Send + Sync + 'static {
    fn authorize_flight(&self, m: &dyn GuestMemory, placing: bool) -> Result<(), String>;
    fn cancelled(&self) -> bool;
}

impl FlightOwner for Job {
    fn authorize_flight(&self, m: &dyn GuestMemory, placing: bool) -> Result<(), String> {
        self.authorize(m, placing)
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || !self.region.current() || self.binding().is_err()
    }
}

impl Aircraft {
    fn ticks(self) -> u32 {
        match self {
            Self::Banshee => TICKS,
            Self::Phantom | Self::Pelican => 420,
        }
    }
}

fn select(
    role: FlyoverRole,
    variant: u8,
    lookup: impl Fn(&str) -> Option<u32>,
) -> Option<(Aircraft, u32)> {
    use Aircraft::*;
    // Fit may have dropped one or both transports. Never put a hostile
    // aircraft in the sky in response to a request for friendly support.
    let candidates: &[Aircraft] = match role {
        FlyoverRole::None => &[],
        FlyoverRole::Support => &[Pelican],
        FlyoverRole::Pressure if variant >= 128 => &[Phantom, Banshee],
        FlyoverRole::Pressure => &[Banshee, Phantom],
    };
    candidates
        .iter()
        .find_map(|&kind| lookup(kind.path()).map(|tag| (kind, tag)))
}

fn route(x: f32, dir: i8, roof: f32) -> Option<[Point; 2]> {
    // Keep both ends inside content/new-map/incursion.yaml's play volume.
    let z = (roof + MARGIN).max(28.);
    let side = 172. * f32::from(dir);
    (matches!(dir, -1 | 1) && roof.is_finite() && z <= 145. && (0.0..=1280.0).contains(&x))
        .then_some([[x, -side, z], [x, side, z]])
}

// A transport can gain one unit of height per unit of horizontal travel.
// Expand each obstacle by the aircraft radius before taking that credit.
// The high crossing stays above the entire strip in either direction.
fn clearance(y: f32, radius: f32, near: f32, far: f32, top: f32) -> f32 {
    let run = (near - y).max(y - far);
    top + radius - (run - radius).max(0.)
}

// A loaded transport can finish vertically over the bay. Only obstacles
// within its swept hull limit that final descent, even on a tall ridge.
fn vertical_limit(center: Point, radius: f32, lo: Point, hi: Point) -> f32 {
    let dx = (lo[0] - center[0]).max(center[0] - hi[0]).max(0.);
    let dy = (lo[1] - center[1]).max(center[1] - hi[1]).max(0.);
    let remaining = radius * radius - dx * dx - dy * dy;
    if remaining < 0. {
        return f32::NEG_INFINITY;
    }
    hi[2] + remaining.sqrt() - center[2]
}

fn path(m: &dyn GuestMemory, tag: u32, at: Point, dir: i8, craft: Aircraft, cargo: bool) -> Option<(Route, f32)> {
    use guest_layout::{ObjectHeader, object::ObjectType};
    let [x, y, mut roof] = at;
    let def = Tags
        .get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi"))
        .ok()??;
    if def == 0 {
        return None;
    }
    let bound = m.f32(def + 4).ok()?;
    let offset = m.vec3(def + 8).ok()?;
    let radius = bound + distance2(offset, [0.; 3]).sqrt();
    if !(bound > 0. && radius < MARGIN) {
        return None;
    }
    let padding = (radius + 1.5).min(MARGIN);
    let mut drop_z = roof + MARGIN;
    let sign = f32::from(dir);
    let center = [x - sign * offset[1], y + sign * offset[0], offset[2]];
    let mut deck = roof + 5.;
    let sweep = if cargo { BAY_SPACING } else { 0. };
    let mut cover = |lo: Point, hi: Point| {
        if cargo {
            // Sweeping towards the near bay is equivalent to extending
            // each obstacle in the opposite direction by the same run.
            let edge = [hi[0] + sweep, hi[1], hi[2]];
            deck = deck.max(vertical_limit(center, bound + 0.6, lo, edge));
        }
        if lo[0] <= x + MARGIN && hi[0] >= x - MARGIN {
            roof = roof.max(hi[2]);
            if lo[0] <= x + padding && hi[0] >= x - padding && hi[2] + padding > drop_z {
                let required = if craft == Aircraft::Banshee {
                    fighter::clearance(y, padding, lo[1], hi[1], hi[2])
                } else {
                    clearance(y, padding, lo[1], hi[1], hi[2])
                };
                drop_z = drop_z.max(required);
            }
        }
    };
    let pool = objects::array(m).ok()??;
    for row in pool.live_iter_all(m).ok()? {
        let (_, header) = row.ok()?;
        let h = ObjectHeader::at(header.addr);
        if !matches!(
            h.object_type(m).ok()?,
            Some(
                ObjectType::Biped
                    | ObjectType::Vehicle
                    | ObjectType::Machine
                    | ObjectType::Scenery
                    | ObjectType::Crate
            )
        ) {
            continue;
        }
        let obj = h.object(m).ok()??;
        let [px, py, pz] = obj.bound_center(m).ok()?;
        let r = obj.bound_radius(m).ok()?;
        if ![px, py, pz, r].iter().all(|v| v.is_finite()) || r < 0. {
            return None;
        }
        cover([px - r, py - r, pz - r], [px + r, py + r, pz + r]);
    }
    for patch in agent::hot::patches::latest().2 {
        let (lo, hi) = patch.grid.bounds();
        if lo[0] <= x + MARGIN && hi[0] >= x - MARGIN - sweep {
            // A whole patch can include the valley floor and a distant
            // ridge. Bound each sample by its incident cells instead.
            let cells = patch.grid.holes.len();
            let cell = (hi[0] - lo[0]) / cells as f32;
            for c in 0..=cells {
                let px = patch.grid.corner(c, 0)[0];
                if (px - x).abs() > MARGIN + cell + sweep {
                    continue;
                }
                for r in 0..=cells {
                    let [_, py, pz] = patch.grid.corner(c, r);
                    cover([px - cell, py - cell, pz], [px + cell, py + cell, pz]);
                }
            }
        }
    }
    for instance in agent::hot::instances::latest().1 {
        for hull in instance.hulls {
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for p in hull.faces.into_iter().flat_map(|f| f.ring) {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            cover(lo, hi);
        }
    }
    let [start, end] = route(x, dir, roof)?;
    let run = (start[1] - y).abs().min((end[1] - y).abs());
    let z = if craft == Aircraft::Banshee {
        fighter::bottom(start[2], drop_z, padding, run)
    } else {
        drop_z.max(start[2] - run + 1.)
    };
    Some((Route { start, hover: [x, y, z], end }, deck))
}

// Start on the final stretch of the surveyed crossing. Over a tall ridge
// this point is already on the 1:1 descent. Keep the full departure.
fn final_approach(mut route: Route, floor: f32, dir: i8) -> Route {
    // Even the largest allowed hull needs 2.5 below it for the probe,
    // 3 above the floor for the capsule and room for hover drift.
    route.hover[2] = route.hover[2].max(floor + MARGIN + 7.);
    route.start[1] = route.hover[1] - f32::from(dir) * ARRIVAL_RUN;
    route.start[2] = route.start[2].min(route.hover[2] + ARRIVAL_RUN);
    route
}

// Reset both representations. Otherwise the next physics step copies
// accumulated fall speed back and the hull descends into its passengers.
pub(in super::super) async fn put(cx: &Cx, p: ShipPut) -> Result<(), RpcError> {
    let object = p.object;
    zero_velocity(cx, p.object).await?;
    ship::put_ship(cx, p)
        .await
        .map_err(|e| unavailable(e.to_string()))?;
    stop_component(cx, object).await
}

pub(super) async fn stop_component(cx: &Cx, object: u32) -> Result<(), RpcError> {
    let still = cx.entry().esp.wrapping_sub(12);
    cx.call(
        GuestCall::new(guest_layout::points::PROJECTILE_COMPONENT_SYNC.base)
            .eax(object)
            .ebx(still)
            .args([0, 1, 0, 0, 0]),
    )
    .await
    .map_err(|e| unavailable(format!("transport component velocity: {e:?}")))?;
    Ok(())
}

pub(super) async fn zero_velocity(cx: &Cx, object: u32) -> Result<(), RpcError> {
    let zero = cx.entry().esp.wrapping_sub(12);
    cx.call(
        GuestCall::new(guest_layout::points::OBJECT_SET_VELOCITY.base)
            .eax(object)
            .ecx(zero)
            .edi(zero)
            .args([0, 0, 0, 0]),
    )
    .await
    .map_err(|e| unavailable(format!("transport velocity: {e:?}")))?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct Station {
    pub id: u32,
    tag: u32,
    hover: Point,
}

impl Station {
    // Keep the entire clearance probe (1.6 tall with 0.55 radius)
    // below the hull, even on a high route over adjoining cliffs.
    pub(super) fn release_height(self, m: &dyn GuestMemory, floor: f32) -> Result<f32, String> {
        self.check(m)?;
        let (_, craft) = objects::get(m, DatumHandle(self.id))
            .map_err(|e| format!("supply aircraft: {e:?}"))?
            .ok_or("lost supply aircraft")?;
        let craft = guest_layout::Object::at(craft.addr);
        let center = craft
            .bound_center(m)
            .map_err(|e| format!("aircraft center: {e:?}"))?;
        let radius = craft
            .bound_radius(m)
            .map_err(|e| format!("aircraft radius: {e:?}"))?;
        let height = center[2] - radius - 2.5;
        if radius > 0. && (3.0..=160.).contains(&(height - floor)) {
            Ok(height)
        } else {
            Err("unsafe capsule release height".into())
        }
    }

    pub(super) fn check(self, m: &dyn GuestMemory) -> Result<(), String> {
        if owned(m, self.id, self.tag).map_err(|e| e.message)?
            && ship::ship_position(m, self.id).is_some_and(|p| distance2(p, self.hover) < 1.)
        {
            return Ok(());
        }
        Err("transport off station".into())
    }
}

// An occupied vehicle, attached object or wreck belongs to the world.
// A bad read never grants motion or erase authority.
pub(in super::super) fn owned(m: &dyn GuestMemory, id: u32, tag: u32) -> Result<bool, RpcError> {
    let read = |e| unavailable(format!("aircraft ownership: {e:?}"));
    let pool = objects::array(m)
        .map_err(read)?
        .ok_or_else(|| unavailable("missing object pool"))?;
    let Some(header) = pool.get(m, DatumHandle(id)).map_err(read)? else {
        return Ok(false);
    };
    let addr = header.body(m).map_err(read)?;
    if addr == 0 {
        return Err(unavailable("aircraft body unavailable"));
    }
    let body = objects::Body::at(addr);
    if guest_layout::ObjectHeader::at(header.addr)
        .flags(m)
        .map_err(read)?
        & guest_layout::object::header::DELETE
        != 0
        || header.kind(m).map_err(read)? != objects::VEHICLE
        || body.definition(m).map_err(read)? != Some(DatumHandle(tag))
        || body.parent(m).map_err(read)?.is_some()
        || body.damage_flags(m).map_err(read)? & DEPLETED != 0
    {
        return Ok(false);
    }
    // A player can board the Warthog while it is still attached.
    // Such a passenger also relinquishes our right to fly or delete
    // the carrier. Check both levels in the same object-pool scan.
    for row in pool.live_iter_all(m).map_err(read)? {
        let (_, rider) = row.map_err(read)?;
        if rider.kind(m).map_err(read)? != objects::BIPED {
            continue;
        }
        let addr = rider.body(m).map_err(read)?;
        if addr == 0 {
            continue;
        }
        let Some(parent) = objects::Body::at(addr).parent(m).map_err(read)? else {
            continue;
        };
        if parent.raw() == id {
            return Ok(false);
        }
        if let Some((objects::VEHICLE, vehicle)) = objects::get(m, parent).map_err(read)?
            && vehicle.parent(m).map_err(read)? == Some(DatumHandle(id))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Clone, Copy)]
enum Action {
    Launch([Point; 2]),
    Fly(ShipPut),
    Remove(u32),
}

impl Action {
    async fn run(self, owner: impl FlightOwner, tag: u32, cx: Cx, scratch: u32) -> Result<Value, RpcError> {
        cx.read(|m| owner.authorize_flight(m, !matches!(self, Self::Remove(_))))
            .map_err(unavailable)?;
        let id = match self {
            Self::Launch([start, end]) => {
                let root =
                    cx.read(|m| Tags.get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi")));
                if !matches!(root, Ok(Some(address)) if address != 0) {
                    return Err(unavailable("aircraft tag unavailable"));
                }
                let forward = [0., end[1].signum(), 0.];
                let id = calls::spawn(&cx, scratch, tag, start, Some((forward, [0., 0., 1.])))
                    .await
                    .map_err(|e| unavailable(format!("aircraft launch: {e:?}")))??;
                return Ok(json!(id));
            }
            Self::Fly(p) => p.object,
            Self::Remove(id) => id,
        };
        if !cx.read(|m| owned(m, id, tag))? {
            return Ok(Value::Null);
        }
        if let Self::Fly(p) = self {
            put(&cx, p).await?;
            return Ok(json!(id));
        }
        cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([id]))
            .await
            .map_err(|e| unavailable(format!("aircraft cleanup: {e:?}")))?;
        Ok(Value::Null)
    }
}

pub(super) struct Pass {
    dir: i8,
    role: FlyoverRole,
    variant: u8,
    aircraft: Option<Aircraft>,
    route: Option<Route>,
    arrival: Option<Point>,
    vehicle: bool,
    approach: Option<Point>,
    arrival_tick: Option<u32>,
    stage: Stage,
    phase: &'static str,
    tag: u32,
    object: Option<u32>,
    pending: Option<(Action, PendingCall)>,
    flights: Flights,
    error: Option<String>,
    // A pickup keeps hovering until the player reaches it.
    hold: bool,
}

impl Pass {
    pub(super) fn new(dir: i8, role: Option<FlyoverRole>, variant: u8) -> Self {
        Self {
            dir,
            role: role.unwrap_or(if dir == 0 {
                FlyoverRole::None
            } else {
                FlyoverRole::Pressure
            }),
            variant,
            aircraft: None,
            route: None,
            arrival: None,
            vehicle: false,
            approach: None,
            arrival_tick: None,
            stage: Stage::Launch,
            phase: if dir == 0 { "off" } else { "ready" },
            tag: 0,
            object: None,
            pending: None,
            flights: Flights::default(),
            error: None,
            hold: false,
        }
    }

    pub(super) fn arrival(m: &dyn GuestMemory, at: Point, dir: i8, vehicle: bool) -> Option<Self> {
        if !matches!(dir, -1 | 1) || !at.iter().all(|v| v.is_finite())
            || at[0].abs() > 6.5 || at[1].abs() > 6.5 || at[2].abs() > 0.2
        {
            return None;
        }
        let mut pass = Self::new(dir, Some(FlyoverRole::Support), 0);
        let craft = pass.select()?;
        pass.arrival = Some(at);
        pass.vehicle = vehicle;
        pass.route = Some(pass.survey(m, at, craft)?);
        Some(pass)
    }

    /// The run's extraction: the starter's surveyed transport, held over a
    /// checked spot until the player reaches it. The low cargo hover is
    /// preferred; a tall neighbour leaves the high one.
    pub(super) fn pickup(m: &dyn GuestMemory, at: Point, dir: i8) -> Option<Self> {
        if !matches!(dir, -1 | 1) || !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut pass = Self::new(dir, Some(FlyoverRole::Support), 0);
        let craft = pass.select()?;
        pass.arrival = Some(at);
        pass.hold = true;
        for vehicle in [true, false] {
            pass.vehicle = vehicle;
            pass.approach = None;
            if let Some(route) = pass.survey(m, at, craft) {
                pass.route = Some(route);
                return Some(pass);
            }
        }
        None
    }

    /// Hold the hover until [`Self::release`]: a full troop bay empties
    /// before the Phantom leaves.
    pub(super) fn hold(&mut self) {
        self.hold = true;
    }

    /// End a held hover. The transport leaves on its surveyed departure.
    pub(super) fn release(&mut self) {
        self.hold = false;
    }

    fn survey(&mut self, m: &dyn GuestMemory, at: Point, craft: Aircraft) -> Option<Route> {
        let (route, deck) = path(m, self.tag, at, self.dir, craft, self.vehicle)?;
        match self.arrival {
            Some(pad) if pad == at => {
                let mut route = final_approach(route, at[2], self.dir);
                if self.vehicle {
                    if deck > at[2] + 8. {
                        return None;
                    }
                    self.approach = Some(route.hover);
                    route.hover[2] = deck;
                }
                Some(route)
            }
            Some(_) => None,
            None => Some(route),
        }
    }

    pub(super) fn view(&self) -> Value {
        json!({"direction":self.dir,"phase":self.phase,"object":self.object,"error":self.error,
            "role":self.role,"variant":self.variant,"aircraft":self.aircraft,
            "hover":self.route.map(|r| r.hover),"overhead":self.station().is_some()})
    }

    pub(super) fn select(&mut self) -> Option<Aircraft> {
        if self.phase == "ready" && self.aircraft.is_none() {
            if let Some((aircraft, tag)) = select(self.role, self.variant, |name| {
                sim_bridge::tag_names::datum_of(name, *b"vehi")
            }) {
                self.aircraft = Some(aircraft);
                self.tag = tag;
            } else {
                self.phase = "missing_tag";
            }
        }
        self.aircraft
    }

    // Measure from the acknowledged spawn, not the Director request.
    // Let the surface settle during the first second over the pad.
    #[cfg(any(feature = "gpu", test))]
    pub(super) fn formation(&self, tick: u32) -> Option<(u32, f32)> {
        if self.error.is_some() || !matches!(self.stage, Stage::Inbound | Stage::Hover) {
            return None;
        }
        let age = tick.wrapping_sub(self.arrival_tick?);
        const DURATION: u32 = ARRIVAL_TICKS + 30;
        (age < DURATION).then_some((self.object?, age as f32 / DURATION as f32))
    }

    pub(super) fn incoming_pelican(&self, m: &dyn GuestMemory) -> Option<Point> {
        let id = self.object?;
        if self.aircraft != Some(Aircraft::Pelican)
            || self.error.is_some() || !matches!(self.stage, Stage::Inbound | Stage::Hover)
            || !owned(m, id, self.tag).ok()?
        {
            return None;
        }
        objects::get(m, DatumHandle(id)).ok()??.1.position(m).ok()
    }

    pub(super) fn inbound_carrier(&self) -> Option<(u32, u32)> {
        if self.arrival.is_some() && self.stage == Stage::Inbound && self.error.is_none() {
            Some((self.object?, self.tag))
        } else {
            None
        }
    }

    pub(super) fn station(&self) -> Option<Station> {
        if self.phase != "hover" || self.error.is_some() {
            return None;
        }
        Some(Station {
            id: self.object?,
            tag: self.tag,
            hover: self.route?.hover,
        })
    }

    // Replace the rest of the hover with a short lateral flight. Only
    // the acknowledged last pose starts another release window.
    pub(super) fn shift_bay(&mut self, tick: u32) -> Result<(), String> {
        let station = self.station().ok_or("no vehicle hover")?;
        if !self.vehicle || self.approach.map(|p| p[0]) != Some(station.hover[0]) {
            return Err("outside surveyed bay".into());
        }
        let route = self.route.as_mut().ok_or("no vehicle route")?;
        let mut next = station.hover;
        next[0] -= BAY_SPACING;
        self.flights.begin(station.id, &[station.hover, next], tick, 24)
            .map_err(|e| e.to_string())?;
        route.hover = next;
        self.stage = Stage::Inbound;
        self.phase = "repositioning";
        Ok(())
    }

    fn next(&mut self, object: u32, tick: u32) -> Result<(), String> {
        let craft = self.aircraft.ok_or("no selected craft")?;
        let route = self.route.ok_or("no flight path")?;
        if self.hold && self.stage == Stage::Hover {
            return self.flights
                .begin(object, &[route.hover, route.hover], tick, HOVER)
                .map_err(|e| e.to_string());
        }
        let travel = if self.arrival.is_some() && self.stage == Stage::Launch {
            self.arrival_tick = Some(tick);
            ARRIVAL_TICKS
        } else {
            (craft.ticks() - HOVER) / 2
        };
        let Some((stage, path, ticks)) = route.leg(self.stage, craft, travel, craft.ticks()) else {
            self.stage = Stage::Removing;
            return Ok(());
        };
        self.stage = stage;
        self.phase = match stage {
            Stage::Hover => "hover",
            Stage::Inbound => "inbound",
            Stage::Outbound => "outbound",
            _ => "flying",
        };
        let high = if stage == Stage::Outbound { route.end[2] } else { route.start[2] };
        if matches!(stage, Stage::Inbound | Stage::Outbound) {
            let gate = self.approach.unwrap_or(route.hover);
            let descent = high - gate[2];
            let inbound = stage == Stage::Inbound;
            let mut points = vec![if inbound { route.start } else { route.end }];
            if descent > 0.01 && !(self.arrival.is_some() && inbound && descent >= ARRIVAL_RUN) {
                let side = if inbound { -self.dir } else { self.dir };
                points.push([gate[0], gate[1] + f32::from(side) * descent, high]);
            }
            if self.approach.is_some() {
                points.push(gate);
                if gate[0] != route.hover[0] {
                    points.push([gate[0], gate[1], route.hover[2]]);
                }
            }
            points.push(route.hover);
            if !inbound {
                points.reverse();
            }
            let vertical = ((gate[2] - route.hover[2]) * 1.75).ceil() as u32;
            return self.flights
                .begin(object, &points, tick, ticks + vertical)
                .map_err(|e| e.to_string());
        }
        self.flights
            .begin(object, &path, tick, ticks)
            .map_err(|e| e.to_string())
    }

    // Drain every submitted call, including a launch racing Stop. An
    // optional launch/flight refusal must not block objective progress.
    // Once we own an aircraft, cleanup must complete before retirement.
    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        owner: &impl FlightOwner,
        calls: &Shared,
        tick: u64,
        launch: Option<Point>,
    ) -> Result<bool, String> {
        let tick = tick as u32;
        let stop = owner.cancelled();
        if let Some((action, ticket)) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return Ok(false);
            };
            let action = *action;
            self.pending = None;
            match answer {
                Err(e) if matches!(action, Action::Remove(_)) => return Err(e.message),
                Err(e) => {
                    self.error = Some(e.message);
                    self.phase = "failed";
                }
                Ok(id) => {
                    self.object = id.as_u64().map(|n| n as u32);
                    let Some(object) = self.object else {
                        self.phase = if matches!(action, Action::Remove(_)) {
                            "ended"
                        } else {
                            "released"
                        };
                        return Ok(true);
                    };
                    if self.flights.is_empty()
                        && !stop
                        && let Err(e) = self.next(object, tick)
                    {
                        self.error = Some(e);
                    }
                }
            }
        }
        let action = if let Some(id) = self.object {
            if !stop
                && self.error.is_none()
                && let Some(s) = self.flights.step(tick).steps.first()
            {
                let (at, forward) = match (self.stage, self.route) {
                    (Stage::Crossing, Some(route)) => fighter::pose(route, s.at, self.dir),
                    _ => (s.at, [0., f32::from(self.dir), 0.]),
                };
                Action::Fly(ShipPut { object: id, at, forward })
            } else {
                self.phase = "removing";
                Action::Remove(id)
            }
        } else if self.phase == "ready"
            && !stop
            && let Some(at) = launch
            && let Some(craft) = self.select()
        {
            let Some(path) = self.survey(m, at, craft) else {
                self.phase = "no_clearance";
                return Ok(true);
            };
            self.route = Some(path);
            self.phase = "launching";
            Action::Launch([path.start, path.end])
        } else {
            return Ok(true);
        };
        let owner = owner.clone();
        let tag = self.tag;
        match calls::submit_incursion(calls, move |cx, scratch| {
            action.run(owner.clone(), tag, cx, scratch)
        }) {
            Ok(ticket) => self.pending = Some((action, ticket)),
            Err(e) if matches!(action, Action::Remove(_)) => return Err(e),
            Err(e) => {
                self.error = Some(e);
                self.phase = "failed";
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn optional_transports_preserve_the_requested_side() {
        use Aircraft::*;
        let all = |_: &str| Some(1);
        let base = |name: &str| (name == Banshee.path()).then_some(2);
        assert_eq!(select(FlyoverRole::None, 255, all), None);
        assert_eq!(select(FlyoverRole::Support, 0, all), Some((Pelican, 1)));
        assert_eq!(select(FlyoverRole::Support, 0, base), None);
        assert_eq!(select(FlyoverRole::Pressure, 127, all), Some((Banshee, 1)));
        assert_eq!(select(FlyoverRole::Pressure, 128, all), Some((Phantom, 1)));
        assert_eq!(select(FlyoverRole::Pressure, 128, base), Some((Banshee, 2)));
        assert!(Phantom.ticks() > Banshee.ticks());
    }

    #[test]
    fn arrival_refuses_bad_pad_coordinates_or_direction_before_tag_lookup() {
        let m = FakeGuest::new();
        for at in [[f32::NAN, 0., 0.], [6.6, 0., 0.], [5., -7., 0.], [5., -4., 1.]] {
            assert!(Pass::arrival(&m, at, 1, false).is_none());
        }
        assert!(Pass::arrival(&m, [5.25, -4.25, 0.], 0, true).is_none());
    }

    #[test]
    fn a_blocked_vehicle_bay_allows_one_surveyed_shift_before_departure() {
        let mut pass = Pass::new(1, Some(FlyoverRole::Support), 0);
        let hover = [5.5, 1.65, 6.25];
        let [start, end] = route(5.5, 1, 50.).unwrap();
        pass.route = Some(Route { start, hover, end });
        pass.approach = Some([5.5, 1.65, 33.]);
        pass.vehicle = true;
        pass.aircraft = Some(Aircraft::Pelican);
        pass.object = Some(7);
        pass.stage = Stage::Inbound;
        pass.next(7, 0).unwrap();
        pass.shift_bay(42).unwrap();
        assert!(pass.station().is_none());
        assert_eq!(pass.flights.step(54).steps[0].at[0], 3.75);
        assert_eq!(pass.flights.step(66).arrived, [7]);
        pass.next(7, 67).unwrap();
        assert_eq!(pass.station().unwrap().hover[0], 2.);
        assert!(pass.shift_bay(68).is_err());
        assert_eq!(pass.flights.step(67 + HOVER).arrived, [7]);
        pass.next(7, 160).unwrap();
        for t in 160..=375 {
            let step = pass.flights.step(t);
            let p = step.steps[0].at;
            if p[0] < 5.499 {
                assert_eq!(p[2], hover[2]);
            }
            if !step.arrived.is_empty() {
                assert_eq!(p, end);
                break;
            }
        }
        assert!(pass.flights.is_empty());
    }

    #[test]
    fn cargo_keeps_the_high_crossing_and_descends_only_over_the_bay() {
        let center = [2., 1., 1.4];
        assert_eq!(vertical_limit(center, 6., [1., 0., 0.], [3., 2., 1.]), 5.6);
        assert!(vertical_limit(center, 6., [9., 0., 0.], [12., 1., 90.]) < 0.);
        for dir in [-1, 1] {
            let mut pass = Pass::new(dir, Some(FlyoverRole::Support), 0);
            let [start, end] = route(2., dir, 96.).unwrap();
            let gate = [2., f32::from(dir), 33.];
            let mut route = final_approach(Route { start, hover: gate, end }, 0., dir);
            pass.approach = Some(gate);
            pass.vehicle = true;
            pass.arrival = Some([2., gate[1], 0.]);
            route.hover[2] = 5.;
            pass.route = Some(route);
            pass.aircraft = Some(Aircraft::Pelican);
            for (start_tick, duration, target) in [
                (0, ARRIVAL_TICKS + 49, route.hover),
                (100, HOVER, route.hover),
                (200, 165 + 49, end),
            ] {
                pass.next(7, start_tick).unwrap();
                for t in 0..=duration {
                    let p = pass.flights.step(start_tick + t).steps[0].at;
                    let run = (p[1] - gate[1]).abs();
                    if p[2] < gate[2] {
                        assert!(run < 0.001 && p[2] >= route.hover[2] - 0.001);
                    } else {
                        assert!((p[2] - (gate[2] + run).min(end[2])).abs() < 0.001);
                    }
                    if t == duration {
                        assert_eq!(p, target);
                    }
                }
                assert!(pass.flights.is_empty());
            }
        }
    }

    #[test]
    fn arrival_uses_only_the_last_approach_and_keeps_hover_and_full_departure() {
        for dir in [-1, 1] {
            for roof in [4., 96.] {
                let at = [5.25, -4.25, 0.];
                let [start, end] = route(at[0], dir, roof).unwrap();
                let hover = [at[0], at[1], MARGIN];
                let approach = final_approach(Route { start, hover, end }, at[2], dir);
                assert!(approach.hover[2] >= MARGIN + 5.5);
                assert_eq!(approach.start[1], at[1] - ARRIVAL_RUN * f32::from(dir));
                let mut pass = Pass::new(dir, Some(FlyoverRole::Support), 0);
                pass.arrival = Some(at);
                pass.route = Some(approach);
                pass.aircraft = Some(Aircraft::Pelican);
                pass.object = Some(7);
                // Every sample stays on the high crossing or its 1:1
                // descent. A direct diagonal would clip the low roof.
                let on_path = |p: Point| {
                    let z = (approach.hover[2] + (p[1] - at[1]).abs()).min(end[2]);
                    assert_eq!(p[0], at[0]);
                    assert!((p[2] - z).abs() < 0.001, "height at {p:?}, expected {z}");
                };
                pass.next(7, 0).unwrap();
                assert!(pass.station().is_none());
                for t in 0..=48 {
                    let p = pass.flights.step(t).steps[0].at;
                    on_path(p);
                    if t == 0 { assert_eq!(p, approach.start); }
                    if t == 48 { assert_eq!(p, approach.hover); }
                }
                assert!(pass.flights.is_empty());
                assert!(pass.station().is_none());
                pass.next(7, 49).unwrap();
                assert_eq!(pass.station().unwrap().id, 7);
                assert_eq!(pass.flights.step(49 + 90).arrived, [7]);
                pass.next(7, 140).unwrap();
                assert!(pass.station().is_none());
                for t in 0..=165 {
                    let p = pass.flights.step(140 + t).steps[0].at;
                    on_path(p);
                    if t == 165 { assert_eq!(p, end); }
                }
                assert!(pass.flights.is_empty());
            }
        }
    }

    #[test]
    fn a_pickup_holds_its_hover_until_released_then_leaves_on_the_full_departure() {
        let at = [1216., 0., 4.];
        let [start, end] = route(at[0], 1, 4.).unwrap();
        let approach = final_approach(Route { start, hover: [at[0], at[1], MARGIN], end }, at[2], 1);
        let mut pass = Pass::new(1, Some(FlyoverRole::Support), 0);
        pass.arrival = Some(at);
        pass.hold = true;
        pass.route = Some(approach);
        pass.aircraft = Some(Aircraft::Pelican);
        pass.object = Some(9);
        pass.next(9, 0).unwrap();
        assert_eq!(pass.flights.step(48).arrived, [9]);
        let mut tick = 49;
        for _ in 0..5 {
            pass.next(9, tick).unwrap();
            assert_eq!(pass.station().unwrap().hover, approach.hover);
            tick += HOVER;
            assert_eq!(pass.flights.step(tick).arrived, [9]);
            tick += 1;
        }
        pass.release();
        pass.next(9, tick).unwrap();
        assert!(pass.station().is_none());
        assert_eq!(pass.phase, "outbound");
        assert!(Pass::pickup(&FakeGuest::new(), [f32::NAN; 3], 1).is_none());
        assert!(Pass::pickup(&FakeGuest::new(), at, 0).is_none());
    }

    #[test]
    fn hover_stops_the_rigid_body_after_a_successful_placement_only() {
        use guest_layout::{entry::{EntryFuture, Regs, Ret, testing}, points};
        for placed in [false, true] {
            let mut m = FakeGuest::new();
            let units = fake::datums::<objects::Header>(&mut m, 0x2_0000, 8);
            m.put_u32(global::OBJECTS.base, units.array.addr);
            let (id, header) = fake::push(&mut m, &units);
            m.map(0x3_0000, 0x1000);
            header.set_body(&mut m, 0x3_0000).unwrap();
            header.set_kind(&mut m, objects::VEHICLE).unwrap();
            let object = id.raw();
            let entry = move |cx: Cx| -> EntryFuture {
                Box::pin(async move {
                    let pose = ShipPut { object, at: [630., 56., 23.], forward: [0., 1., 0.] };
                    assert_eq!(put(&cx, pose).await.is_ok(), placed);
                    Ok(Ret::new(0, 0))
                })
            };
            let run = testing::run(&entry, m, Regs::default(), |_, _| Regs {
                eax: u32::from(placed),
                ..Regs::default()
            });
            assert_eq!(run.result, Ok(Ret::new(0, 0)));
            assert_eq!(run.calls.len(), if placed { 3 } else { 2 });
            assert_eq!(run.calls[0].target, points::OBJECT_SET_VELOCITY.base);
            assert_eq!(run.calls[1].target, points::OBJECT_SET_TRANSFORM.base);
            if placed {
                let sync = &run.calls[2];
                assert_eq!(sync.target, points::PROJECTILE_COMPONENT_SYNC.base);
                assert_eq!(sync.eax, Some(object));
                assert_eq!(sync.ebx, run.calls[0].ecx);
                assert_eq!(&sync.args[..], &[0, 1, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn move_and_remove_require_the_same_unoccupied_aircraft() {
        let mut m = FakeGuest::new();
        let units = fake::datums::<objects::Header>(&mut m, 0x2_0000, 8);
        m.put_u32(global::OBJECTS.base, units.array.addr);
        let (id, header) = fake::push(&mut m, &units);
        let tag = DatumHandle(0xe410_029c);
        let body = objects::Body::at(0x3_0000);
        m.map(body.addr, 0x1000);
        header.set_body(&mut m, body.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        body.set_definition(&mut m, Some(tag)).unwrap();
        body.set_parent(&mut m, None).unwrap();
        assert!(owned(&m, id.raw(), tag.raw()).unwrap());
        let station = Station {
            id: id.raw(),
            tag: tag.raw(),
            hover: [0., 0., 28.],
        };
        body.set_position(&mut m, station.hover).unwrap();
        m.put_f32(
            body.addr + guest_layout::Object::BOUND_CENTER.offset + 8,
            27.,
        );
        m.put_f32(body.addr + guest_layout::Object::BOUND_RADIUS.offset, 6.);
        assert_eq!(station.release_height(&m, 4.).unwrap(), 18.5);
        assert!(station.release_height(&m, 17.).is_err());
        let flags = header.addr + guest_layout::ObjectHeader::FLAGS.offset;
        m.put_u8(flags, guest_layout::object::header::DELETE);
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        m.put_u8(flags, 0);
        assert!(!owned(&m, id.raw() ^ 0x1_0000, tag.raw()).unwrap());
        assert!(!owned(&m, id.raw(), tag.raw() ^ 1).unwrap());
        body.set_damage_flags(&mut m, DEPLETED).unwrap();
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        body.set_damage_flags(&mut m, 0).unwrap();
        let (_, rider) = fake::push(&mut m, &units);
        let passenger = objects::Body::at(0x4_0000);
        m.map(passenger.addr, 0x1000);
        rider.set_body(&mut m, passenger.addr).unwrap();
        rider.set_kind(&mut m, objects::BIPED).unwrap();
        passenger.set_parent(&mut m, Some(id)).unwrap();
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        let (car, cargo) = fake::push(&mut m, &units);
        let chassis = objects::Body::at(0x5_0000);
        m.map(chassis.addr, 0x1000);
        cargo.set_body(&mut m, chassis.addr).unwrap();
        cargo.set_kind(&mut m, objects::VEHICLE).unwrap();
        passenger.set_parent(&mut m, Some(car)).unwrap();
        chassis.set_parent(&mut m, Some(id)).unwrap();
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        chassis.set_parent(&mut m, None).unwrap();
        assert!(owned(&m, id.raw(), tag.raw()).unwrap());
    }

    #[test]
    fn transports_descend_after_the_ridge_and_climb_before_the_far_wall() {
        for dir in [-1, 1] {
            let y = 55. * f32::from(dir);
            let radius = 8.;
            let z = clearance(y, radius, -18., 18., 45.).max(20.);
            assert_eq!(z, 24.);
            assert_eq!(clearance(y, radius, y - 2., y + 2., 45.), 53.);
            let [start, end] = route(335., dir, 45.).unwrap();
            let hover = [335., y, z];
            let mut pass = Pass::new(dir, Some(FlyoverRole::Pressure), 200);
            pass.aircraft = Some(Aircraft::Phantom);
            pass.route = Some(Route { start, hover, end });
            pass.next(8, 0).unwrap();
            for t in 0..=165 {
                let p = pass.flights.step(t).steps[0].at;
                if p[1].abs() <= 18. + radius {
                    assert!(p[2] >= 45. + radius - 0.01);
                }
                if t == 165 { assert_eq!(p, hover); }
            }
            pass.next(8, 166).unwrap();
            assert_eq!(pass.flights.step(166 + HOVER).steps[0].at, hover);
            pass.next(8, 167 + HOVER).unwrap();
            assert_eq!(pass.flights.step(167 + HOVER + 165).steps[0].at, end);
        }
    }

    #[test]
    fn formation_tracks_the_acknowledged_starter_and_ends_during_hover() {
        let mut pass = Pass::new(1, Some(FlyoverRole::Support), 0);
        let [start, end] = route(335., 1, 10.).unwrap();
        let hover = [335., -62., 28.];
        pass.aircraft = Some(Aircraft::Pelican);
        pass.route = Some(Route { start, hover, end });
        pass.arrival = Some(hover);
        let begin = u32::MAX - 20;
        assert_eq!(pass.formation(begin), None);
        pass.object = Some(0xe1290007);
        pass.next(0xe1290007, begin).unwrap();
        assert_eq!(pass.formation(begin), Some((0xe1290007, 0.)));
        assert_eq!(pass.formation(begin.wrapping_add(39)), Some((0xe1290007, 0.5)));
        pass.next(0xe1290007, 29).unwrap();
        assert!(pass.formation(29).is_some());
        assert_eq!(pass.formation(begin.wrapping_add(78)), None);
        pass.error = Some("cancelled".into());
        assert_eq!(pass.formation(30), None);
    }

    #[test]
    fn both_transports_require_acknowledged_hover_before_deployment() {
        for (dir, role, craft) in [
            (1, FlyoverRole::Pressure, Aircraft::Phantom),
            (-1, FlyoverRole::Support, Aircraft::Pelican),
        ] {
            let mut pass = Pass::new(dir, Some(role), 200);
            let [start, end] = route(335., dir, 10.).unwrap();
            let hover = [335., -62., 28.];
            pass.aircraft = Some(craft);
            pass.route = Some(Route { start, hover, end });
            pass.object = Some(8);
            pass.next(8, 10).unwrap();
            assert!(pass.formation(11).is_none());
            assert_eq!(pass.flights.step(175).steps[0].at, hover);
            assert!(pass.station().is_none());
            pass.next(8, 183).unwrap();
            assert_eq!(pass.station().unwrap().id, 8);
            assert!(pass.flights.step(183 + HOVER - 1).arrived.is_empty());
            assert_eq!(pass.flights.step(183 + HOVER).arrived, [8]);
            pass.next(8, 184 + HOVER).unwrap();
            assert!(pass.station().is_none());
            assert_eq!(pass.flights.step(184 + HOVER + 165).steps[0].at, end);
        }
    }

    #[test]
    fn both_directions_cross_above_roofs_then_end() {
        for dir in [-1, 1] {
            let path = route(284., dir, 35.).unwrap();
            assert_eq!(path[0][1], -172. * f32::from(dir));
            let mut flights = Flights::default();
            flights.begin(8, &path, 10, TICKS).unwrap();
            let step = flights.step(10 + TICKS / 2).steps[0];
            assert_eq!(step.at, [284., 0., 47.]);
            assert_eq!(step.forward, [0., f32::from(dir), 0.]);
            assert_eq!(flights.step(10 + TICKS).arrived, [8]);
            assert!(flights.is_empty());
        }
        assert!(route(284., 1, 150.).is_none());
        assert!(route(284., 0, 0.).is_none());
    }
}
