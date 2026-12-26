//! The drop ships of a script's squads on the host: `drop_squad`
//! (docs/formats/rules/rules-engine-host.md, "Drop ships").
//!
//! The map's Firefight kit parks one ship of a kind (`ff_ship_<kind>`), and
//! `crate::firefight::ship` has the engine calls that seat a squad in it,
//! hold it in the air and unload it. Firefight's director never runs in a
//! match of a script, so the trip is flown here, on the authority alone:
//!
//! ```text
//!  sent     flies in     unloads    flies out    parked again
//!   |---------- 8 s --------|- 2 s -|---- 8 s ----|
//!   the squad is aboard     the squad and those the ship had no seat for
//!                           are on the ground
//! ```
//!
//! [`DropShips::boundary`] makes no engine call: it says what the boundary
//! does ([`Act`]), and the async body does it ([`apply`]). A client runs none
//! of it. It is sent the ship by the vehicle's own entity, which each put
//! marks as moved, and the riders by theirs and by the actor channel
//! (`crate::actor_net::host`), as every squad is.

use std::collections::VecDeque;

use ::firefight::spot::hover_height;
use ::firefight::{Route, ShipKind, Spot};
use guest_layout::entry::Cx;
use guest_layout::{GuestMemory, MemFault, points};

use super::squads::{self, Place};
use super::vehicles::Flights;
use crate::firefight::guest::{KitLayout, world_box};
use crate::firefight::ship::{self, Boarding, FLY_TICKS, ShipPut, UNLOAD_TICKS};
use crate::rules::runtime::Call;

/// The guest calls a trip makes.
pub const GUEST_CALLS: &[u32] = ship::GUEST_CALLS;
/// The most squads that wait for a ship that is out: every slot once.
pub const MAX_WAITING: usize = 16;

/// The scenario's vehicle placements, and a placement's position and yaw.
const VEHICLES: (u32, u32) = (0x70, 0x54);
const PLACEMENT_POSITION: u32 = 0x08;
const PLACEMENT_YAW: u32 = 0x14;

/// One thing a trip does at a boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Put the ship at the start of its way in, held in the air, with the
    /// squad in its seats. Nothing is placed when no one gets a seat.
    Board { squad: Place, ship: u32, seats: u8, at: ShipPut },
    /// Where the ship is on this tick.
    Fly(ShipPut),
    /// Everyone aboard leaves.
    Unload(u32),
    /// Back to where the map parks it. A ship that is gone is no error: a
    /// new round makes its own.
    Park(ShipPut),
}

impl Act {
    pub fn name(&self) -> &'static str {
        match self {
            Act::Board { .. } => "drop_squad",
            Act::Fly(_) => "drop ship: fly",
            Act::Unload(_) => "drop ship: unload",
            Act::Park(_) => "drop ship: park",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leg {
    /// The squad was to board at the last boundary.
    Boarding,
    In,
    /// Over the place until this tick.
    Unloading(u32),
    Out,
}

#[derive(Clone, Debug, PartialEq)]
struct Trip {
    ship: u32,
    squad: Place,
    /// Those the ship had no seat for, who are put on the ground under it as
    /// it unloads.
    rest: i32,
    route: Route,
    home: ShipPut,
    leg: Leg,
}

/// The ships a script has out, and the squads that wait for one.
#[derive(Clone, Debug, Default)]
pub struct DropShips {
    waiting: VecDeque<Place>,
    trips: [Option<Trip>; ShipKind::ALL.len()],
    flights: Flights,
}

impl DropShips {
    /// Whether a ship is out or a squad waits for one.
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty() || self.trips.iter().any(Option::is_some)
    }

    /// One boundary: takes the squads to drop out of `calls`, moves every
    /// trip on and adds what the trips do. Answers why a squad does not come.
    pub fn boundary(
        &mut self,
        m: &dyn GuestMemory,
        kit: Option<&KitLayout>,
        tick: u32,
        calls: &mut Vec<Call>,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        for call in std::mem::take(calls) {
            match call {
                Call::DropSquad(p) if self.waiting.len() >= MAX_WAITING => {
                    errors.push(format!("squad {} is not sent: {MAX_WAITING} wait for a ship already", p.slot));
                }
                Call::DropSquad(p) => self.waiting.push_back(p),
                Call::EraseSquad(slot) => {
                    self.forget(slot);
                    calls.push(Call::EraseSquad(slot));
                }
                other => calls.push(other),
            }
        }
        if !self.busy() {
            return errors;
        }
        let Some(kit) = kit else {
            errors.extend(self.waiting.drain(..).map(|_| squads::NO_KIT.to_string()));
            return errors;
        };
        for i in 0..self.trips.len() {
            if let Some(trip) = self.trips[i].take() {
                self.trips[i] = self.step(m, kit, tick, trip, calls, &mut errors);
            }
        }
        let flown = self.flights.step(tick);
        for s in flown.steps {
            calls.push(Call::Ship(Act::Fly(ShipPut { object: s.object, at: s.at, forward: s.forward })));
        }
        for ship in flown.arrived {
            self.arrived(ship, tick, calls);
        }
        self.send(m, kit, tick, calls, &mut errors);
        errors
    }

    /// The squad in `slot` was removed: it neither waits for a ship nor has
    /// anyone left to put down. A ship that is out goes on without it.
    fn forget(&mut self, slot: u8) {
        self.waiting.retain(|p| p.slot != slot);
        for trip in self.trips.iter_mut().flatten().filter(|t| t.squad.slot == slot) {
            trip.rest = 0;
        }
    }

    /// The trip after this tick; none when it is over early.
    fn step(
        &mut self,
        m: &dyn GuestMemory,
        kit: &KitLayout,
        tick: u32,
        mut trip: Trip,
        calls: &mut Vec<Call>,
        errors: &mut Vec<String>,
    ) -> Option<Trip> {
        if ship::ship_position(m, trip.ship).is_none() {
            self.flights.stop(trip.ship);
            errors.push(format!("the ship of squad {} is gone", trip.squad.slot));
            return None;
        }
        match trip.leg {
            Leg::Boarding => {
                let aboard = aboard(m, kit, &trip);
                if aboard == 0 {
                    // The engine refused the boarding, and the log says why.
                    self.flights.stop(trip.ship);
                    calls.push(Call::Ship(Act::Park(trip.home)));
                    return None;
                }
                trip.rest = if trip.rest == 0 { 0 } else { trip.squad.count.saturating_sub(aboard).max(0) };
                trip.leg = Leg::In;
            }
            Leg::Unloading(until) if tick >= until => {
                if let Err(e) = self.flights.begin(trip.ship, &trip.route.fly_out(), tick, FLY_TICKS) {
                    errors.push(e.to_string());
                    calls.push(Call::Ship(Act::Park(trip.home)));
                    return None;
                }
                trip.leg = Leg::Out;
            }
            Leg::In | Leg::Unloading(_) | Leg::Out => {}
        }
        Some(trip)
    }

    /// A ship is at the end of its flight in or out.
    fn arrived(&mut self, ship: u32, tick: u32, calls: &mut Vec<Call>) {
        let Some(slot) = self.trips.iter_mut().find(|t| matches!(t, Some(t) if t.ship == ship)) else {
            return;
        };
        let Some(trip) = slot else { return };
        if trip.leg == Leg::Out {
            calls.push(Call::Ship(Act::Park(trip.home)));
            *slot = None;
            return;
        }
        calls.push(Call::Ship(Act::Unload(ship)));
        if trip.rest > 0 {
            calls.push(Call::PlaceSquad(Place { count: trip.rest, ..trip.squad.clone() }));
            trip.rest = 0;
        }
        trip.leg = Leg::Unloading(tick.saturating_add(UNLOAD_TICKS));
    }

    /// Sends each waiting squad whose ship is parked, in the order they
    /// were asked for.
    fn send(
        &mut self,
        m: &dyn GuestMemory,
        kit: &KitLayout,
        tick: u32,
        calls: &mut Vec<Call>,
        errors: &mut Vec<String>,
    ) {
        for squad in std::mem::take(&mut self.waiting) {
            let kind = match ship_for(kit, &squad.class) {
                Ok(kind) => kind,
                Err(why) => {
                    errors.push(why);
                    continue;
                }
            };
            if self.trips[kind.index()].is_some() {
                self.waiting.push_back(squad);
                continue;
            }
            match launch(m, kit, kind, squad) {
                Ok((trip, seats)) => {
                    if let Err(e) = self.flights.begin(trip.ship, &trip.route.fly_in(), tick, FLY_TICKS) {
                        errors.push(e.to_string());
                        continue;
                    }
                    let at = head(trip.ship, &trip.route);
                    calls.push(Call::Ship(Act::Board { squad: trip.squad.clone(), ship: trip.ship, seats, at }));
                    self.trips[kind.index()] = Some(trip);
                }
                Err(why) => errors.push(why),
            }
        }
    }

    /// Every ship that is out is parked again and no squad waits, for a new
    /// round and for a script that stops.
    pub fn take_out(&mut self) -> Vec<Call> {
        self.waiting.clear();
        self.flights = Flights::default();
        self.trips.iter_mut().filter_map(Option::take).map(|t| Call::Ship(Act::Park(t.home))).collect()
    }

    /// The state was put back to an earlier one, where these trips are not
    /// known: a ship stays where it is until it is sent again.
    pub fn reverted(&mut self) {
        *self = Self::default();
    }
}

/// The members of the trip's squad in its ship.
fn aboard(m: &dyn GuestMemory, kit: &KitLayout, trip: &Trip) -> i32 {
    let Ok(squad) = crate::firefight::guest::squad_index(kit, trip.squad.slot) else { return 0 };
    let units = ship::new_units(m, squad, trip.ship, &[]);
    units.into_iter().filter(|(_, aboard)| *aboard).count() as i32
}

/// Where a ship begins its way in, facing along it. The ends of a way are
/// apart, so it always has a heading.
fn head(ship: u32, route: &Route) -> ShipPut {
    let along: [f32; 3] = std::array::from_fn(|i| route.hover[i] - route.run_in[i]);
    let length = along.iter().map(|v| v * v).sum::<f32>().sqrt();
    let forward = if length > 1e-4 { along.map(|v| v / length) } else { [1.0, 0.0, 0.0] };
    ShipPut { object: ship, at: route.run_in, forward }
}

/// The kind of ship a class comes in and the kit parks, or why there is
/// none.
pub fn ship_for(kit: &KitLayout, class: &str) -> Result<ShipKind, String> {
    let row = squads::row(kit, class).ok_or_else(|| format!("{}, not \"{class}\"", squads::has(kit)))?;
    let kind = kit
        .factions
        .get(&row)
        .copied()
        .and_then(ShipKind::for_faction)
        .ok_or_else(|| format!("no drop ship carries \"{class}\": place the squad on foot"))?;
    if kit.ships[kind.index()].is_none() {
        return Err(format!("this map has no {} to bring \"{class}\": place the squad on foot", kind.name()));
    }
    Ok(kind)
}

/// Where the map parks the vehicle of a placement.
fn home(m: &dyn GuestMemory, ship: u32, placement: i16) -> Result<ShipPut, MemFault> {
    let scnr = m.u32(points::SCENARIO.base)?;
    let missing = MemFault { addr: scnr + VEHICLES.0, len: 4, write: false };
    let index = u32::try_from(placement).ok().filter(|&i| m.u32(scnr + VEHICLES.0).is_ok_and(|n| i < n));
    let at = m.u32(scnr + VEHICLES.0 + 4)? + index.ok_or(missing)? * VEHICLES.1;
    let yaw = m.f32(at + PLACEMENT_YAW)?;
    Ok(ShipPut { object: ship, at: m.vec3(at + PLACEMENT_POSITION)?, forward: [yaw.cos(), yaw.sin(), 0.0] })
}

/// The trip that brings `squad` to its place, and the seats of its ship.
fn launch(m: &dyn GuestMemory, kit: &KitLayout, kind: ShipKind, squad: Place) -> Result<(Trip, u8), String> {
    let slot = squad.slot;
    let at = squad.at.ok_or_else(|| format!("the place of squad {slot} has no position"))?;
    let to = Spot::from_world(at, None, squad.facing).map_err(|e| e.to_string())?.point();
    let placement = kit.ships[kind.index()].ok_or_else(|| format!("this map has no {}", kind.name()))?;
    let ship = ship::placed_ship(m, placement).ok_or_else(|| format!("the map's {} is gone", kind.name()))?;
    let seats = ship::tag_seats(m, ship).ok_or_else(|| format!("the map's {} has no seats", kind.name()))?;
    let bounds = world_box(m).ok_or("the map's bounds are not known, so no ship can fly in")?;
    let route = Route::to(to, hover_height(kind), bounds)
        .ok_or_else(|| format!("the place of squad {slot} is outside the map"))?;
    let home = home(m, ship, placement).map_err(|e| format!("{e:?}"))?;
    let rest = squad.count;
    Ok((Trip { ship, squad, rest, route, home, leg: Leg::Boarding }, seats))
}

/// What the script's `drop_squad` calls ask that the map does not have.
pub fn problems(classes: &[&str], kit: &KitLayout) -> Vec<String> {
    classes.iter().filter(|c| squads::row(kit, c).is_some()).filter_map(|c| ship_for(kit, c).err()).collect()
}

/// Does one act.
pub async fn apply(cx: &Cx, act: &Act) -> anyhow::Result<()> {
    match *act {
        Act::Board { ref squad, ship, seats, at } => {
            let r = squads::ready(cx, squad)?;
            ship::ground_under(cx, r.scratch, r.spot).await?;
            ship::put_ship(cx, at).await?;
            ship::hover(cx, ship, true).await?;
            ship::place_squad_in(cx, &r.kit, Boarding { placement: r.placement, ship, capacity: seats }).await?;
            Ok(())
        }
        Act::Fly(put) => ship::put_ship(cx, put).await,
        Act::Unload(ship) => ship::unload(cx, ship).await,
        Act::Park(put) => {
            if cx.read(|m| ship::ship_position(m, put.object)).is_none() {
                return Ok(());
            }
            ship::put_ship(cx, put).await
        }
    }
}
