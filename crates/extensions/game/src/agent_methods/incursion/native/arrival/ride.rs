//! The one opening Warthog. Stage it in its own empty bay, attach it
//! within the same guest job and ease it onto the suspension.
use super::*;
use crate::firefight::{
    guest,
    ship::{self, ShipPut},
};
use guest_layout::{DatumHandle, Unit, entry::GuestCall, points, tags::GroupTag, view::Tags};

const HOG: &str = r"objects\vehicles\warthog\warthog";
const SEAT: u32 = 12;
// The large-cargo marker on the opening Pelican is aft of its origin.
const TAIL: f32 = 1.661632;
const ROAD: Point = [1., 0., 0.];

pub(super) fn bay() -> Option<Point> {
    // The second parking space is visible over the player's weapon.
    // Keep the near space clear for a player walking out from spawn.
    parking(11)
}

fn parking(col: usize) -> Option<Point> {
    let patch = agent::hot::patches::latest()
        .2
        .into_iter()
        .find(|p| p.solid && p.id == "live.0.ground.0.-1" && p.grid.at == [0, -1])?;
    let at = patch.grid.corner(col, 64);
    (!patch.grid.hole(col, 63) && at[2].abs() < 0.2 && at[0] == col as f32 * 0.5 && at[1] == 0.)
        .then_some(at)
}

pub(super) fn hover([x, y, z]: Point, dir: i8) -> Point {
    [x, y + f32::from(dir) * TAIL, z]
}

fn clear(m: &dyn GuestMemory, at: Point, carrier: Option<u32>) -> bool {
    // At low hover the Pelican's bounding sphere reaches the bay.
    // Exclude only the verified parent, never a unit underneath it.
    parking(if at[0] == 2. { 4 } else { 11 }) == Some(at)
        && [-0.62, 0., 0.62]
            .into_iter()
            .all(|dx| clearance(m, [at[0] + dx, at[1], at[2]], false, 2., carrier).is_ok())
}

#[derive(Clone, Copy)]
struct Kit {
    tag: u32,
    carrier: u32,
    label: u32,
}

fn kit(m: &dyn GuestMemory) -> Option<Kit> {
    let lookup = |name| sim_bridge::tag_names::datum_of(name, *b"vehi");
    let carrier = lookup(r"objects\vehicles\pelican\pelican")?;
    let tag = lookup(HOG)?;
    let sid = |s| sim_bridge::step_structure::string_id(m, s).flatten();
    let label = sid("pelican_lc")?;
    let base = Tags
        .get(m, DatumHandle(carrier), GroupTag::from_chars(*b"vehi"))
        .ok()??;
    if base == 0 || m.u32(base.checked_add(0x1c8)?).ok()? != 14 {
        return None;
    }
    let rows = m.u32(base.checked_add(0x1cc)?).ok()?;
    let row = rows.checked_add(SEAT * 0xb0)?;
    (rows != 0
        && label != 0
        && m.u32(row.checked_add(4)?).ok()? == label
        && m.u32(row.checked_add(8)?).ok()? == sid("pelican_sc_01")?)
    .then_some(Kit {
        tag,
        carrier,
        label,
    })
}

#[derive(Clone, Copy)]
struct Load {
    kit: Kit,
    vehicle: u32,
    ship: u32,
}

// Bleed off the descent before the tyres touch. A free fall from even
// six units can spin the car sideways on the pad's slight crossfall.
fn lower_to([x, y, z]: Point, ground: Point) -> Option<Point> {
    let gap = z - ground[2] - 0.45;
    if (x - ground[0]).hypot(y - ground[1]) > 0.25 || !(0.01..=9.).contains(&gap) {
        return None;
    }
    Some([x, y, z - (gap * 0.18).clamp(0.06, 0.32).min(gap)])
}

impl Load {
    fn aboard(self, m: &dyn GuestMemory) -> Option<bool> {
        let (objects::VEHICLE, b) = objects::get(m, DatumHandle(self.vehicle)).ok()?? else {
            return None;
        };
        if b.definition(m).ok()? != Some(DatumHandle(self.kit.tag)) {
            return None;
        }
        match b.parent(m).ok()? {
            None => Some(false),
            Some(parent)
                if parent.raw() == self.ship
                    && i32::from(Unit::at(b.addr).seat(m).ok()?) == SEAT as i32 =>
            {
                Some(true)
            }
            _ => None,
        }
    }

    async fn lower(self, owner: Owner, cx: Cx) -> calls::Outcome {
        let next = cx.read(|m| {
            owner.authorize_flight(m, true).map_err(unavailable)?;
            if !flyover::owned(m, self.vehicle, self.kit.tag)? {
                return Ok(None);
            }
            Ok::<_, RpcError>(
                ship::ship_position(m, self.vehicle).and_then(|at| lower_to(at, owner.ground)),
            )
        })?;
        let Some(at) = next else {
            return Ok(Value::Null);
        };
        flyover::put(
            &cx,
            ShipPut {
                object: self.vehicle,
                at,
                forward: ROAD,
            },
        )
        .await?;
        Ok(json!(self.vehicle))
    }

    async fn release(
        self,
        owner: Owner,
        station: flyover::Station,
        cx: Cx,
        scratch: u32,
    ) -> calls::Outcome {
        let [x, y, z] = owner.ground;
        if !guest::ground(&cx, scratch, [x, y], z + 2., z - 2.)
            .await
            .map_err(|e| unavailable(e.to_string()))?
            .is_some_and(|floor| (floor - z).abs() < 0.2)
        {
            return Ok(Value::Null);
        }
        let safe = cx.read(|m| {
            owner.authorize_flight(m, true).map_err(unavailable)?;
            station.check(m).map_err(unavailable)?;
            Ok::<_, RpcError>(
                station.id == self.ship
                    && self.aboard(m) == Some(true)
                    && ship::free_seats(m, self.vehicle, 1) == Some(1)
                    && clear(m, owner.ground, Some(self.ship)),
            )
        })?;
        if !safe {
            return Ok(Value::Null);
        }
        ship::unload(&cx, self.ship)
            .await
            .map_err(|e| unavailable(e.to_string()))?;
        // Turn the just-released chassis to face the road before the
        // first free simulation step. Never recall an occupied vehicle.
        let at = cx.read(|m| {
            owner.authorize_flight(m, true).map_err(unavailable)?;
            if self.aboard(m) != Some(false) || !flyover::owned(m, self.vehicle, self.kit.tag)? {
                return Ok(None);
            }
            Ok::<_, RpcError>(ship::ship_position(m, self.vehicle))
        })?;
        if let Some(at) = at {
            flyover::put(
                &cx,
                ShipPut {
                    object: self.vehicle,
                    at,
                    forward: ROAD,
                },
            )
            .await?;
        }
        Ok(json!(self.vehicle))
    }
}

impl Kit {
    async fn stage(
        self,
        owner: Owner,
        carrier: Option<u32>,
        cx: Cx,
        scratch: u32,
    ) -> calls::Outcome {
        let [x, y, z] = owner.ground;
        let floor = guest::ground(&cx, scratch, [x, y], z + 2., z - 2.)
            .await
            .map_err(|e| unavailable(e.to_string()))?
            .filter(|f| (*f - z).abs() < 0.2)
            .ok_or_else(|| unavailable("vehicle bay lost its floor"))?;
        cx.read(|m| {
            owner.authorize_flight(m, true).map_err(unavailable)?;
            if !clear(m, owner.ground, None) {
                return Err(unavailable("vehicle bay obstructed"));
            }
            Ok(())
        })?;
        let vehicle = calls::spawn(
            &cx,
            scratch,
            self.tag,
            [x, y, floor + 0.8],
            Some((ROAD, [0., 0., 1.])),
        )
        .await
        .map_err(|e| unavailable(format!("opening vehicle: {e:?}")))??;
        if let Some(ship) = carrier
            && cx.read(|m| {
                owner.authorize_flight(m, true).map_err(unavailable)?;
                Ok::<_, RpcError>(
                    flyover::owned(m, ship, self.carrier)? && flyover::owned(m, vehicle, self.tag)?,
                )
            })?
        {
            cx.call(
                GuestCall::new(points::UNIT_ENTER_VEHICLE.base)
                    .ebx(ship)
                    .args([vehicle, self.label]),
            )
            .await
            .map_err(|e| unavailable(format!("opening vehicle seat: {e:?}")))?;
        }
        Ok(json!(vehicle))
    }
}

pub(super) struct Ride {
    kit: Kit,
    load: Option<Load>,
    carrier: Option<u32>,
    pending: Option<PendingCall>,
    obstructed: Option<u32>,
    passenger: Option<Passenger>,
    phase: &'static str,
}

// One placement after landing. If the Marine gets out to wait beside
// the empty car, the first driver entry can pick them up once.
#[derive(Default)]
struct Passenger {
    landed: Option<u32>,
    pending: Option<PendingCall>,
    receipt: Option<Value>,
    waiting: Option<[u32; 2]>,
}

impl Passenger {
    fn advance(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        owner: &Owner,
        load: Load,
        tick: u32,
    ) {
        if let Some(ticket) = &self.pending {
            if let Some(result) = ticket.outcome() {
                self.pending = None;
                if let Some(receipt) = &mut self.receipt {
                    receipt["pickup"] = result.unwrap_or_else(|e| json!({"reason":e.message}));
                } else {
                    let value =
                        result.unwrap_or_else(|e| json!({"phase":"skipped","reason":e.message}));
                    if let (Some(actor), Some(unit)) =
                        (value["actor"].as_u64(), value["unit"].as_u64())
                        && !runtime::passenger::driving(m, load.vehicle)
                    {
                        self.waiting = Some([actor as u32, unit as u32]);
                    }
                    self.receipt = Some(value);
                }
            }
            return;
        }
        let age = tick.wrapping_sub(*self.landed.get_or_insert(tick));
        if let Some(receipt) = &mut self.receipt {
            let Some(crew) = self.waiting else { return };
            if age > 900 || owner.cancelled() {
                self.waiting = None;
                return;
            }
            if !runtime::passenger::driving(m, load.vehicle) {
                return;
            }
            self.waiting = None;
            let Ok(Some((objects::BIPED, b))) = objects::get(m, DatumHandle(crew[1])) else {
                return;
            };
            if b.parent(m).ok() != Some(None) {
                return;
            }
            let guard = owner.clone();
            match calls::submit_incursion(calls, move |cx, _| {
                let guard = guard.clone();
                async move {
                    let pad = guard.ground;
                    runtime::passenger::rejoin(guard, load.vehicle, load.kit.tag, pad, crew, cx)
                        .await
                        .map_err(unavailable)
                }
            }) {
                Ok(ticket) => self.pending = Some(ticket),
                Err(reason) => receipt["pickup"] = json!({"reason":reason}),
            }
            return;
        }
        if age < 18 {
            return;
        }
        let guard = owner.clone();
        match calls::submit_incursion(calls, move |cx, scratch| {
            let guard = guard.clone();
            async move {
                runtime::passenger::board(
                    guard.clone(),
                    load.vehicle,
                    load.kit.tag,
                    guard.ground,
                    cx,
                    scratch,
                )
                .await
                .map_err(unavailable)
            }
        }) {
            Ok(ticket) => self.pending = Some(ticket),
            Err(reason) => self.receipt = Some(json!({"phase":"skipped","reason":reason})),
        }
    }
}

impl Ride {
    pub(super) fn prepare(m: &dyn GuestMemory, at: Point, passenger: bool) -> Option<Self> {
        if !clear(m, at, None) {
            return None;
        }
        Some(Self {
            kit: kit(m)?,
            load: None,
            carrier: None,
            pending: None,
            obstructed: None,
            passenger: passenger.then(Passenger::default),
            phase: "reserved",
        })
    }
    pub(super) fn view(&self) -> Value {
        json!({"phase":self.phase,"vehicle":self.load.map(|l|l.vehicle),"carrier":self.carrier,
            "passenger":self.passenger.as_ref().and_then(|p|p.receipt.as_ref())})
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
            || self
                .passenger
                .as_ref()
                .is_some_and(|p| p.pending.is_some() || p.waiting.is_some())
    }
    pub(super) fn attached(&self, m: &dyn GuestMemory) -> Option<u32> {
        let load = self.load?;
        load.aboard(m)?.then_some(load.vehicle)
    }
    pub(super) fn marker(
        &self,
        m: &dyn GuestMemory,
        flight: &Pass,
    ) -> Option<(&'static str, Point)> {
        if let Some(l) = self.load
            && l.aboard(m) == Some(false)
            && let (objects::VEHICLE, b) = objects::get(m, DatumHandle(l.vehicle)).ok()??
            && b.damage_flags(m).ok()? & guest_layout::object::DEPLETED == 0
        {
            return Some(("Warthog", ship::ship_position(m, l.vehicle)?));
        }
        Some(("Pelican", flight.incoming_pelican(m)?))
    }
    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        owner: &mut Owner,
        flight: &mut Pass,
        departed: bool,
        tick: u32,
    ) -> Result<(), String> {
        if let Some(ticket) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return Ok(());
            };
            self.pending = None;
            let response = match answer {
                Ok(value) => value,
                Err(e) => {
                    self.phase = "failed";
                    return Err(e.message);
                }
            };
            if self.phase == "loading" {
                let vehicle = response.as_u64().ok_or("missing vehicle receipt")? as u32;
                self.load = Some(Load {
                    vehicle,
                    kit: self.kit,
                    ship: self.carrier.unwrap_or(u32::MAX),
                });
            }
            self.phase = match (self.phase, response.is_null()) {
                ("unloading", true) => "holding",
                ("unloading" | "lowering", false) => "lowering",
                ("lowering", true) => "released",
                _ => "tracking",
            };
        }
        if matches!(self.phase, "parked" | "released")
            && let (Some(passenger), Some(load)) = (&mut self.passenger, self.load)
        {
            passenger.advance(m, calls, owner, load, tick);
        }
        if self.phase == "reserved" {
            let carrier = flight
                .inbound_carrier()
                .filter(|(_, tag)| *tag == self.kit.carrier)
                .map(|p| p.0);
            if carrier.is_none() && !departed {
                return Ok(());
            }
            let kit = self.kit;
            let guard = owner.clone();
            self.pending = Some(calls::submit_incursion(calls, move |cx, scratch| {
                kit.stage(guard.clone(), carrier, cx, scratch)
            })?);
            self.carrier = carrier;
            self.phase = "loading";
        } else if matches!(
            self.phase,
            "lost" | "parked" | "released" | "retired" | "failed"
        ) {
            return Ok(());
        } else if let Some(load) = self.load {
            if self.phase == "lowering" {
                let guard = owner.clone();
                self.pending = Some(calls::submit_incursion(calls, move |cx, _| {
                    load.lower(guard.clone(), cx)
                })?);
                return Ok(());
            }
            match load.aboard(m) {
                Some(false) => {
                    self.phase = if self.phase == "tracking" && self.carrier.is_none() {
                        "parked"
                    } else {
                        "released"
                    }
                }
                None => self.phase = "lost",
                Some(true) if departed => self.phase = "retired",
                Some(true) => {
                    self.phase = "aboard";
                    if let Some(station) = flight.station() {
                        if !clear(m, owner.ground, Some(load.ship)) {
                            let since = *self.obstructed.get_or_insert(tick);
                            if tick.wrapping_sub(since) >= 42
                                && let Some(other) = parking(4)
                                && owner.ground[0] - other[0] == flyover::BAY_SPACING
                                && clear(m, other, Some(load.ship))
                            {
                                flight.shift_bay(tick)?;
                                owner.ground = other;
                                self.obstructed = None;
                            }
                            return Ok(());
                        }
                        self.obstructed = None;
                        let guard = owner.clone();
                        self.pending = Some(calls::submit_incursion(calls, move |cx, scratch| {
                            load.release(guard.clone(), station, cx, scratch)
                        })?);
                        self.phase = "unloading";
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lowering_eases_off_above_the_tyres_and_does_not_recall_a_loose_car() {
        let floor = [5.5, 0., 0.03];
        let mut p = [5.5, 0., 8.9];
        let mut steps = 0;
        while let Some(next) = lower_to(p, floor) {
            assert!(next[2] < p[2] && next[2] >= 0.479);
            steps += 1;
            assert!(steps < 50);
            p = next;
        }
        assert!(p[2] < 0.5);
        assert_eq!(lower_to([5.95, 0., 5.], floor), None);
        assert_eq!(lower_to([5.5, 0., 0.1], floor), None);
    }
    #[test]
    fn both_cargo_approaches_centre_on_the_forward_bay() {
        let at = [2., 0., 0.01];
        for dir in [-1, 1] {
            let [x, y, z] = hover(at, dir);
            assert_eq!([x, y - f32::from(dir) * TAIL, z], at);
            assert!((y + 4.25).abs() > 2.5);
        }
    }
}
