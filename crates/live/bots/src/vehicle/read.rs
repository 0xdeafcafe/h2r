//! Vehicles in guest memory (docs/live/bots/bots.md, section 3.9, "Fields"):
//! the vehicle objects, their seats from the `vehi` tag, and who sits
//! where. Everything here works on [`GuestMemory`], so the tests run on
//! synthetic guest memory.
//!
//! - object `+0x14` the parent (a rider's vehicle, a turret's mount),
//!   `+0x64`/`+0x70`/`+0x7c` position, forward and up (relative to the
//!   parent when there is one), `+0xec` body vitality, `+0x10a` damage
//!   flags (bit 2 depleted);
//! - unit `+0x1fc` the seat (`i16`, -1 none);
//! - `vehi` `+0x1f0` the vehicle type (`u16`), `+0x1c8`/`+0x1cc` the seats
//!   block (`0xb0` each), a seat's `+0` its flags (bit 2 driver, bit 3
//!   gunner).

use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use guest_layout::tags::GroupTag;
use guest_layout::view::{Tags, objects, players};

use super::{Class, Rider, Riding, Seat, SeatRole, Sight, Vehicle};
use crate::brain::Vec3;
use crate::guest::BODY_DEPLETED;

type R<T> = Result<T, MemFault>;

mod entry;
pub use entry::unit_eye;

/// Unit `+0x1fc`: the seat in the vehicle it rides (`i16`, -1 none).
/// Confirmed (`crates/live/live-telemetry/src/layout.rs`, `UNIT_SEAT`): the
/// enter-vehicle routine `0xea1f0` stores it (`0xea405`), leaving stores
/// -1 (`0xea995`).
pub const UNIT_SEAT: u32 = 0x1fc;
/// `vehi` `+0x1f0`: the vehicle type (`u16`; 5 and 6 are compared by the
/// vehicle code, `0xef545`: the fighter and the turret).
pub const VEHI_TYPE: u32 = 0x1f0;
/// `vehi` `+0x1c8`: the seats block's count, then its pointer.
pub const VEHI_SEATS: u32 = 0x1c8;
/// A seat definition's size (`0xea330`: `imul edi,0xb0`).
pub const SEAT_STRIDE: u32 = 0xb0;
/// A seat definition's `+0`: its flags (`u32`).
pub const SEAT_FLAGS: u32 = 0;
pub const SEAT_DRIVER: u32 = 1 << 2;
pub const SEAT_GUNNER: u32 = 1 << 3;
/// Entered only to take the seat it boards from its rider.
pub const SEAT_BOARDING: u32 = 1 << 11;
/// Only a unit no player drives may sit here.
pub const SEAT_NOT_PLAYER: u32 = 1 << 16;
/// Seats looked at per vehicle, at most.
pub const MAX_SEATS: i32 = 16;

const VEHI: GroupTag = GroupTag::from_chars(*b"vehi");

pub(crate) type VehicleHeader = (DatumHandle, objects::Header);

/// Nested seat and marker buffers follow the observation back to the
/// reader. Filtered-out vehicles also return their buffers here.
#[derive(Default)]
pub(crate) struct SeatBuffers(Vec<Vec<Seat>>);

impl SeatBuffers {
    pub(crate) fn save(&mut self, seats: Vec<Seat>) {
        if !seats.is_empty() {
            self.0.push(seats);
        }
    }

    pub(crate) fn clear_sight(&mut self, sight: &mut Sight) {
        sight.riding = None;
        for vehicle in sight.vehicles.drain(..) {
            self.save(vehicle.seats);
        }
    }

    fn take(&mut self, count: usize) -> Vec<Seat> {
        let mut seats = self
            .0
            .iter()
            .position(|s| s.len() == count)
            .map_or_else(Vec::new, |i| self.0.swap_remove(i));
        seats.resize_with(count, || Seat {
            role: SeatRole::Passenger,
            rider: None,
            entries: Vec::new(),
            boards: None,
        });
        seats
    }
}

struct Definition {
    class: Class,
    alternate_fire: bool,
    hull: Option<[f32; 2]>,
    gun: Option<crate::arms::Profile>,
    seats: Vec<Seat>,
}

/// A vehicle's tag: its class and its seats' roles.
fn definition(
    m: &dyn GuestMemory,
    def: DatumHandle,
    body: objects::Body,
    world: [Vec3; 3],
    buffers: &mut SeatBuffers,
) -> R<Option<Definition>> {
    let Some(tag) = Tags.entry(m, def)? else {
        return Ok(None);
    };
    if tag.group(m)? != VEHI {
        return Ok(None);
    }
    let vehi = tag.address(m)?;
    if vehi == 0 {
        return Ok(None);
    }
    let class = Class::from_type(m.u16(vehi + VEHI_TYPE)?);
    let count = m.i32(vehi + VEHI_SEATS)?.clamp(0, MAX_SEATS) as u32;
    let base = if count > 0 {
        m.u32(vehi + VEHI_SEATS + 4)?
    } else {
        0
    };
    let mut flags = [0; MAX_SEATS as usize];
    let flags = &mut flags[..count as usize];
    for (i, flag) in flags.iter_mut().enumerate() {
        *flag = m.u32(base + i as u32 * SEAT_STRIDE + SEAT_FLAGS)?;
    }
    let mode = entry::model(m, vehi).ok().flatten();
    let mut seats = buffers.take(flags.len());
    for (i, (role, seat)) in seat_roles(flags).zip(&mut seats).enumerate() {
        // Seat rules at 0xc8c87 and 0xc92c0. Boarding seats target a
        // normal seat by its signed index at +0x3e.
        let address = base + i as u32 * SEAT_STRIDE;
        let flags = flags[i];
        seat.boards = (flags & (1 << 11) != 0)
            .then(|| m.u16(address + 0x3e).ok().filter(|&n| u32::from(n) < count))
            .flatten();
        let eligible = flags & SEAT_NOT_PLAYER == 0 && (flags & (1 << 11) == 0 || seat.boards.is_some());
        seat.role = if class != Class::Turret {
            role
        } else if flags & (SEAT_DRIVER | SEAT_GUNNER) != 0 {
            SeatRole::Gunner
        } else {
            SeatRole::Passenger
        };
        seat.rider = None;
        if !eligible || entry::read_into(m, mode, address, body, world, &mut seat.entries).is_err()
        {
            seat.entries.clear();
        }
    }
    let alternate_fire = class == Class::Fighter && fighter_secondary(m, vehi).unwrap_or(false);
    // The collision model's box, then the render model's bounds; the tag's
    // bounding radius only when neither reads (said once).
    let hull = entry::collision_hull(m, vehi)
        .ok()
        .flatten()
        .or_else(|| mode.and_then(|mode| entry::hull(m, mode).ok().flatten()))
        .or_else(|| {
            let hull = radius_hull(m.f32(vehi + OBJE_BOUNDING_RADIUS).ok()?)?;
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                eprintln!(
                    "bots: a vehicle's collision and model bounds do not read; its size is a guess from its bounding radius"
                );
            });
            Some(hull)
        });
    let gun = vehicle_gun(m, vehi);
    Ok(Some(Definition {
        class,
        alternate_fire,
        hull,
        gun,
        seats,
    }))
}

/// `vehi` (`obje`) `+4`: the bounding radius (`f32`, world units).
pub const OBJE_BOUNDING_RADIUS: u32 = 0x4;

/// The clearance a tag's bounding radius implies, the last resort for a
/// vehicle whose collision and model bounds do not read (a converted Halo 1 or Halo 3 vehicle's own
/// size, rather than a Halo 2 constant for its class): the half-width and
/// the height, `None` when the radius is not a believable one.
pub fn radius_hull(radius: f32) -> Option<[f32; 2]> {
    (radius.is_finite() && (0.3..=12.0).contains(&radius))
        .then(|| [(radius * 0.6).clamp(0.15, 7.0), (radius * 0.7).clamp(0.2, 8.0)])
}

/// The handling of the vehicle's own first weapon (the unit's weapons block
/// at `+0x1c0`): its projectile's speed and reach, which the gunner leads
/// and ranges by. `None` when the vehicle carries none or it does not read.
fn vehicle_gun(m: &dyn GuestMemory, vehi: u32) -> Option<crate::arms::Profile> {
    if m.i32(vehi + 0x1c0).ok()? < 1 {
        return None;
    }
    let block = m.u32(vehi + 0x1c4).ok()?;
    if block == 0 {
        return None;
    }
    let weapon = entry::reference(m, block + 4, *b"weap").ok()??;
    crate::arms::WeaponDef::profile(m, weapon).ok()
}

/// The fighter uses the secondary fire input when its weapon has a second
/// trigger and barrel. Retail Ascension's second barrel is banshee_bomb.
fn fighter_secondary(m: &dyn GuestMemory, vehi: u32) -> R<bool> {
    // unit.txt: the unit's weapon references are a block at +0x1c0.
    if m.i32(vehi + 0x1c0)? < 1 {
        return Ok(false);
    }
    let block = m.u32(vehi + 0x1c4)?;
    if block == 0 {
        return Ok(false);
    }
    let Some(weapon) = entry::reference(m, block + 4, *b"weap")? else {
        return Ok(false);
    };
    Ok(m.i32(weapon + crate::arms::WEAP_TRIGGERS)? >= 2
        && m.i32(weapon + crate::arms::WEAP_BARRELS)? >= 2)
}

/// The seats' roles from their flags. With no driver's seat flagged at
/// all, the first seat that is not a gunner's drives (a guess for a tag
/// read wrong rather than a vehicle nobody drives).
pub fn roles(flags: &[u32]) -> Vec<SeatRole> {
    seat_roles(flags).collect()
}

fn seat_roles(flags: &[u32]) -> impl Iterator<Item = SeatRole> + '_ {
    let backup = flags
        .iter()
        .all(|f| f & SEAT_DRIVER == 0)
        .then(|| flags.iter().position(|f| f & SEAT_GUNNER == 0))
        .flatten();
    flags.iter().enumerate().map(move |(i, f)| {
        if f & SEAT_DRIVER != 0 || backup == Some(i) {
            SeatRole::Driver
        } else if f & SEAT_GUNNER != 0 {
            SeatRole::Gunner
        } else {
            SeatRole::Passenger
        }
    })
}

/// The vehicle `id`'s seats as the engine offers them: each seat's role,
/// boarding target and resolved entry points (`0xc6fb0`) with their
/// admission limits (`0xc9040`). `None` when `id` is no live vehicle or
/// its tag does not read. Riders are not filled (`sim.interaction`).
pub fn seats(m: &dyn GuestMemory, id: DatumHandle) -> R<Option<Vec<Seat>>> {
    let Some(body) = vehicle_body(m, Some(id))? else {
        return Ok(None);
    };
    let Some(def) = body.definition(m)? else {
        return Ok(None);
    };
    let world = world_pose(m, body)?;
    let mut buffers = SeatBuffers::default();
    Ok(definition(m, def, body, world, &mut buffers)?.map(|d| d.seats))
}

/// An object's own pose: position, forward, up.
fn pose(m: &dyn GuestMemory, body: objects::Body) -> R<[Vec3; 3]> {
    Ok([body.position(m)?, body.forward(m)?, body.up(m)?])
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `local` (a pose relative to `parent`) in the world: the parent's
/// forward, left (up cross forward) and up are the local X, Y and Z.
pub fn compose(parent: [Vec3; 3], local: [Vec3; 3]) -> [Vec3; 3] {
    let [p, f, u] = parent;
    let l = cross(u, f);
    let dir = |v: Vec3| {
        [
            f[0] * v[0] + l[0] * v[1] + u[0] * v[2],
            f[1] * v[0] + l[1] * v[1] + u[1] * v[2],
            f[2] * v[0] + l[2] * v[1] + u[2] * v[2],
        ]
    };
    let at = dir(local[0]);
    [
        [p[0] + at[0], p[1] + at[1], p[2] + at[2]],
        dir(local[1]),
        dir(local[2]),
    ]
}

/// The vehicle object `h` names, if it is a live vehicle: its body.
fn vehicle_body(m: &dyn GuestMemory, h: Option<DatumHandle>) -> R<Option<objects::Body>> {
    let Some(h) = h else { return Ok(None) };
    Ok(match objects::get(m, h)? {
        Some((objects::VEHICLE, body)) => Some(body),
        _ => None,
    })
}

/// A vehicle's pose in the world: its own, under each vehicle it is
/// mounted on (a turret's is relative to its mount).
fn world_pose(m: &dyn GuestMemory, body: objects::Body) -> R<[Vec3; 3]> {
    let mut out = pose(m, body)?;
    let mut at = body;
    for _ in 0..4 {
        let Some(parent) = vehicle_body(m, at.parent(m)?)? else {
            break;
        };
        out = compose(pose(m, parent)?, out);
        at = parent;
    }
    Ok(out)
}

/// Where the unit whose body is `body` is in the world: in a vehicle, the
/// vehicle's position (a rider's own `+0x64` is relative to it, as Live
/// telemetry reads riders); on foot, its own.
pub fn unit_position(m: &dyn GuestMemory, body: objects::Body) -> R<Vec3> {
    match vehicle_body(m, body.parent(m)?)? {
        Some(v) => Ok(world_pose(m, v)?[0]),
        None => body.position(m),
    }
}

/// Whose finger fires the weapon `weapon` (its object datum): the biped
/// that holds it, or — for a weapon mounted on a vehicle or turret — the
/// player seated at it. The sim's shot accounting reads this
/// (docs/live/sim-bench/sim.md §6): a handheld weapon's holder comes back for
/// the caller to map to a player; a mounted one is resolved here,
/// because the engine fires it from the seat, not from a biped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FiredBy {
    /// A biped holds it: the unit to map to a player.
    Holder(DatumHandle),
    /// A vehicle or turret fires it, and this player (its slot in the
    /// players array) sits at the seat that fires.
    Seated(u32),
}

/// A weapon's firer ([`FiredBy`]). `None` when the weapon or its
/// parent does not read, or a mounted one has nobody seated at it.
pub fn firing_player(m: &dyn GuestMemory, weapon: DatumHandle) -> R<Option<FiredBy>> {
    let Some((objects::WEAPON, gun)) = objects::get(m, weapon)? else {
        return Ok(None);
    };
    let Some(parent) = gun.parent(m)? else {
        return Ok(None);
    };
    match objects::get(m, parent)? {
        Some((objects::BIPED, _)) => Ok(Some(FiredBy::Holder(parent))),
        Some((objects::VEHICLE, body)) => {
            Ok(seated_firer(m, parent, body)?.map(FiredBy::Seated))
        }
        _ => Ok(None),
    }
}

/// The rider whose seat fires a weapon attached to the vehicle `vehicle`
/// (its body `body`): a turret's gunner, a driving vehicle's driver, else
/// the only rider. Its slot in the players array; `None` when the tag
/// does not read or nobody rides.
fn seated_firer(m: &dyn GuestMemory, vehicle: DatumHandle, body: objects::Body) -> R<Option<u32>> {
    let Some(def) = body.definition(m)? else {
        return Ok(None);
    };
    let Some(tag) = Tags.entry(m, def)? else {
        return Ok(None);
    };
    if tag.group(m)? != VEHI {
        return Ok(None);
    }
    let vehi = tag.address(m)?;
    if vehi == 0 {
        return Ok(None);
    }
    let class = Class::from_type(m.u16(vehi + VEHI_TYPE)?);
    let count = m.i32(vehi + VEHI_SEATS)?.clamp(0, MAX_SEATS) as u32;
    let base = if count > 0 {
        m.u32(vehi + VEHI_SEATS + 4)?
    } else {
        0
    };
    let mut flags = [0u32; MAX_SEATS as usize];
    let flags = &mut flags[..count as usize];
    for (i, flag) in flags.iter_mut().enumerate() {
        *flag = m.u32(base + i as u32 * SEAT_STRIDE + SEAT_FLAGS)?;
    }
    let seats = roles(flags);
    let mut firer = None;
    let mut any = None;
    if let Some(players) = players::array(m)? {
        for record in players.live_iter(m, 16)? {
            let (handle, p) = record?;
            if !p.listed(m)? {
                continue;
            }
            let Some(unit) = p.unit(m)? else {
                continue;
            };
            let Some((objects::BIPED, rider)) = objects::get(m, unit)? else {
                continue;
            };
            if rider.parent(m)? != Some(vehicle) {
                continue;
            }
            let seat = m.u16(rider.addr + UNIT_SEAT)? as i16;
            let Some(&role) = usize::try_from(seat).ok().and_then(|i| seats.get(i)) else {
                continue;
            };
            any.get_or_insert(u32::from(handle.index()));
            let wants = if class == Class::Turret {
                SeatRole::Gunner
            } else {
                SeatRole::Driver
            };
            if role == wants {
                firer = Some(u32::from(handle.index()));
                break;
            }
        }
    }
    Ok(firer.or(any))
}

/// What a phantom sees of vehicles: working vehicles, their occupants
/// and its own seat. Outside a game, or with no objects, the view is empty.
pub fn sight(m: &dyn GuestMemory, machine: [u8; 6]) -> R<Sight> {
    let mut out = Sight::default();
    sight_into(m, machine, &mut out, None, &mut SeatBuffers::default())?;
    Ok(out)
}

fn sight_into(
    m: &dyn GuestMemory,
    machine: [u8; 6],
    out: &mut Sight,
    headers: Option<&[VehicleHeader]>,
    buffers: &mut SeatBuffers,
) -> R<()> {
    let mut riding = None;
    let result = sight_all(m, out, headers, buffers, |seat, rider| {
        if rider == machine {
            riding = Some(seat);
        }
    });
    out.riding = riding;
    result
}

/// [`sight_into`] for no machine in particular: every rider's seat and
/// machine go to `rider` in the order the walk finds them, and the last
/// one of a machine is its seat.
fn sight_all(
    m: &dyn GuestMemory,
    out: &mut Sight,
    headers: Option<&[VehicleHeader]>,
    buffers: &mut SeatBuffers,
    mut rider: impl FnMut(Riding, [u8; 6]),
) -> R<()> {
    buffers.clear_sight(out);
    let mut read_vehicle = |h: DatumHandle, header: objects::Header| -> R<()> {
        if header.body(m)? == 0 {
            return Ok(());
        }
        let body = objects::Body::at(header.body(m)?);
        if body.damage_flags(m)? & BODY_DEPLETED != 0 {
            return Ok(());
        }
        let Some(def) = body.definition(m)? else {
            return Ok(());
        };
        // A vehicle whose tag does not read is no use to a bot.
        let [position, forward, up] = world_pose(m, body)?;
        if !position
            .into_iter()
            .chain(forward)
            .chain(up)
            .all(f32::is_finite)
        {
            return Ok(());
        }
        let Some(Definition {
            class,
            alternate_fire,
            hull,
            gun,
            seats,
        }) = definition(m, def, body, [position, forward, up], buffers)
            .ok()
            .flatten()
        else {
            return Ok(());
        };
        let read_state = || -> R<_> {
            let parent = body.parent(m)?;
            let on = vehicle_body(m, parent)?.and(parent).map(DatumHandle::raw);
            Ok((on, body.health(m)?))
        };
        let (on, health) = match read_state() {
            Ok(state) => state,
            Err(fault) => {
                buffers.save(seats);
                return Err(fault);
            }
        };
        out.vehicles.push(Vehicle {
            id: h.raw(),
            class,
            position,
            forward,
            up,
            health,
            alternate_fire,
            hull,
            gun,
            on,
            seats,
        });
        Ok(())
    };
    if let Some(headers) = headers {
        for &(h, header) in headers {
            read_vehicle(h, header)?;
        }
    } else if let Some(array) = objects::array(m)? {
        for record in array.live_iter_all(m)? {
            let (h, header) = record?;
            if header.kind(m)? == objects::VEHICLE {
                read_vehicle(h, header)?;
            }
        }
    }
    if out.vehicles.is_empty() {
        return Ok(());
    }
    let Some(players) = players::array(m)? else {
        return Ok(());
    };
    for record in players.live_iter(m, 16)? {
        let (handle, p) = record?;
        if !p.listed(m)? {
            continue;
        }
        let Some(unit) = p.unit(m)? else { continue };
        let Some((kind, body)) = objects::get(m, unit)? else {
            continue;
        };
        if kind != objects::BIPED || body.damage_flags(m)? & BODY_DEPLETED != 0 {
            continue;
        }
        let Some(parent) = body.parent(m)? else {
            continue;
        };
        let seat = m.u16(body.addr + UNIT_SEAT)? as i16;
        let Some(v) = out.vehicles.iter_mut().find(|v| v.id == parent.raw()) else {
            continue;
        };
        let Some(s) = usize::try_from(seat).ok().and_then(|i| v.seats.get_mut(i)) else {
            continue;
        };
        s.rider = Some(Rider {
            player: u32::from(handle.index()),
            team: i16::from(p.team(m)?),
        });
        rider(
            Riding {
                vehicle: v.id,
                seat: seat as u16,
                role: s.role,
            },
            crate::guest::player_key(m, &p)?,
        );
    }
    Ok(())
}

/// [`sight`] in a multiplayer game only (as [`crate::guest::perceive`]
/// gates it), and nothing on a fault: vehicles are extra, a bot that
/// cannot read them plays on foot.
pub fn sight_in_game(m: &dyn GuestMemory, machine: [u8; 6]) -> Sight {
    let mut out = Sight::default();
    sight_in_game_into(m, machine, &mut out, None, &mut SeatBuffers::default());
    out
}

pub(crate) fn sight_in_game_into(
    m: &dyn GuestMemory,
    machine: [u8; 6],
    out: &mut Sight,
    headers: Option<&[VehicleHeader]>,
    buffers: &mut SeatBuffers,
) {
    let multiplayer = m
        .u32(points::GAME_GLOBALS.base)
        .ok()
        .filter(|&g| g != 0)
        .and_then(|g| m.u32(g + crate::guest::OPTIONS).ok())
        == Some(crate::guest::MODE_MULTIPLAYER);
    if !multiplayer {
        buffers.clear_sight(out);
        return;
    }
    match headers {
        // The tick's vehicles from the shared walk: read once for every
        // bot (crate::tick_reads), each taking a copy and its own seat.
        Some(headers) => crate::tick_reads::with(
            |r| &mut r.sight,
            |old| SharedSight::read(m, headers, old),
            |shared| shared.copy_into(machine, out, buffers),
        ),
        None => {
            if sight_into(m, machine, out, None, buffers).is_err() {
                buffers.clear_sight(out);
            }
        }
    }
}

/// The vehicles of a tick as every bot reads them, but for its own seat
/// (crate::tick_reads).
#[derive(Default)]
pub(crate) struct SharedSight {
    sight: Sight,
    /// Each rider's seat and machine, in the walk's order.
    riders: Vec<(Riding, [u8; 6])>,
    /// A fault leaves every bot on foot, as it left each.
    failed: bool,
    buffers: SeatBuffers,
}

impl SharedSight {
    fn read(m: &dyn GuestMemory, headers: &[VehicleHeader], old: Option<SharedSight>) -> Self {
        let mut s = old.unwrap_or_default();
        s.riders.clear();
        let riders = &mut s.riders;
        s.failed = sight_all(
            m,
            &mut s.sight,
            Some(headers),
            &mut s.buffers,
            |seat, machine| riders.push((seat, machine)),
        )
        .is_err();
        s
    }

    /// What [`sight_in_game_into`] would have read for `machine`.
    fn copy_into(&self, machine: [u8; 6], out: &mut Sight, buffers: &mut SeatBuffers) {
        buffers.clear_sight(out);
        if self.failed {
            return;
        }
        for v in &self.sight.vehicles {
            let mut seats = buffers.take(v.seats.len());
            seats.clone_from_slice(&v.seats);
            out.vehicles.push(Vehicle {
                id: v.id,
                class: v.class,
                position: v.position,
                forward: v.forward,
                up: v.up,
                health: v.health,
                alternate_fire: v.alternate_fire,
                hull: v.hull,
                gun: v.gun,
                on: v.on,
                seats,
            });
        }
        out.riding = self
            .riders
            .iter()
            .rev()
            .find(|(_, rider)| *rider == machine)
            .map(|&(seat, _)| seat);
    }
}

#[cfg(test)]
mod tests;
