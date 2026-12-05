//! `sim.interaction` (docs/extensions/agent/agent-api-sim.md,
//! "sim.interaction"): what a local player can pick up or enter now. The
//! record the retail search `0x151110` chose and the prompt it shows are
//! read as they are; the per-vehicle and per-weapon tests are worked out
//! here from the same fields the retail tests read, so a failed boarding
//! or pickup names the test it failed. Nothing here writes.
//!
//! - Seat entry, `0xc9040(unit, seat, marker_forward)` with the entry
//!   point in `edi`, for each instance `0xc6fb0` resolves: the eye to the
//!   point under `entry_radius` (seat `+0x98`); the aim (unit `+0x168`) to
//!   the point within `entry_marker_facing_angle` (`+0xa0`); 180 degrees
//!   less the angle between the marker's forward and the way to it within
//!   `entry_marker_cone_angle` (`+0x9c`); the unit's speed relative to the
//!   vehicle within `maximum_relative_velocity` (`+0xa4`). The entry points
//!   come from `bots::vehicle::read::seats`.
//! - The eye, `0xcafc0` for a biped on foot: its origin raised by the
//!   standing (`bipd +0x218`) to crouching (`+0x21c`) camera height,
//!   weighted by the crouch (unit `+0x2c4`).
//! - Weapon reach, `0x151780`: the unit's bounding radius plus
//!   `[0x44ae90]` (0.3), and `[0x45dc68]` (0.1) more when the weapon has a
//!   multiplayer type (`weap +0x290`), must exceed the distance between
//!   the two bounding-sphere centres.

use agent_proto::sim::interaction::{
    EntryGate, InteractionParams, InteractionReply, Record, SeatGates, VehicleGates, WeaponReach,
};
use agent_proto::sim::objects::handle;
use agent_proto::{RpcError, code};
use bots::vehicle::{Entry, SeatRole};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::GroupTag;
use guest_layout::view::Tags;
use guest_layout::DatumHandle;
use sim_state::{ObjectKind, ObjectView};

/// The interaction records (`[0x4ed284] + user * 0x94`, the record at
/// `+0x80`; `game_vr::pickup_cue`).
const INTERACTIONS: u32 = 0x004e_d284;
const INTERACTION_STRIDE: u32 = 0x94;
const RECORD: u32 = 0x80;
/// The user HUD states (`[0x5023f4] + user * 0x4e0`): the prompt's text at
/// `+0x220`, shown `+0x444` (`game_core::hud_kit`).
const USER_HUDS: u32 = 0x0050_23f4;
const USER_HUD_LEN: u32 = 0x4e0;
const PROMPT_TEXT: u32 = 0x220;
const PROMPT_ID: u32 = 0x440;
const PROMPT_SHOWN: u32 = 0x444;
/// Unit fields: aim, crouch; body damage flags bit 2 (depleted, the eye
/// then comes from a marker, not the biped heights).
const UNIT_AIM: u32 = 0x168;
const UNIT_CROUCH: u32 = 0x2c4;
/// Biped tag: the standing and crouching camera heights.
const BIPD_STANDING: u32 = 0x218;
const BIPD_CROUCHING: u32 = 0x21c;
/// Weapon tag: the multiplayer weapon type.
const WEAP_MP_TYPE: u32 = 0x290;
/// `[0x44ae90]` and `[0x45dc68]`.
const PICKUP_REACH: f32 = 0.3;
const MP_REACH: f32 = 0.1;

fn fault(e: MemFault) -> RpcError {
    RpcError::new(code::UNAVAILABLE, format!("guest memory at {:#x} faulted", e.addr))
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// The angle between `a` and `b` in degrees (0 when either is zero).
fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    let n = length(a) * length(b);
    if n <= f32::EPSILON {
        return 0.0;
    }
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / n;
    cos.clamp(-1.0, 1.0).acos().to_degrees()
}

/// What the unit with sight point `eye`, aim `aim` and velocity
/// `unit_velocity` meets at `entry` of a vehicle moving at
/// `vehicle_velocity` (`0xc9040`).
pub fn entry_gate(
    eye: [f32; 3],
    aim: [f32; 3],
    unit_velocity: [f32; 3],
    vehicle_velocity: [f32; 3],
    entry: &Entry,
) -> EntryGate {
    let way = sub(entry.at, eye);
    let distance = length(way);
    let aim_angle = angle(aim, way);
    let approach_angle = 180.0 - angle(entry.forward, way);
    let relative_speed = length(sub(unit_velocity, vehicle_velocity));
    let aim_limit = entry.look.to_degrees();
    let cone = entry.facing.to_degrees();
    let mut fails = Vec::new();
    if !(entry.radius > distance) {
        fails.push("distance".to_owned());
    }
    if aim_angle > aim_limit {
        fails.push("aim".to_owned());
    }
    if approach_angle > cone {
        fails.push("cone".to_owned());
    }
    if relative_speed > entry.max_distance {
        fails.push("speed".to_owned());
    }
    EntryGate {
        at: entry.at,
        distance,
        radius: entry.radius,
        aim_angle,
        aim_limit,
        approach_angle,
        cone,
        relative_speed,
        speed_limit: entry.max_distance,
        fails,
    }
}

/// The record's raw words as the answer names them; `None` for no kind.
pub fn record(kind: u16, detail: u8, object: u32) -> Option<Record> {
    let what = match kind {
        0 => return None,
        1 | 7 => "weapon",
        4..=6 => "seat",
        _ => "other",
    };
    Some(Record { kind, what: what.to_owned(), detail, object: handle(object) })
}

fn read_record(m: &dyn GuestMemory, user: u32) -> Result<Option<Record>, MemFault> {
    let table = m.u32(INTERACTIONS)?;
    if table == 0 {
        return Ok(None);
    }
    let at = table.wrapping_add(user * INTERACTION_STRIDE + RECORD);
    let kind = m.u16(at)?;
    let object = m.u32(at + 4)?;
    if object == u32::MAX {
        return Ok(None);
    }
    Ok(record(kind, m.u8(at + 2)?, object))
}

fn prompt(m: &dyn GuestMemory, user: u32) -> Result<Option<String>, MemFault> {
    let huds = m.u32(USER_HUDS)?;
    if huds == 0 {
        return Ok(None);
    }
    let state = huds.wrapping_add(user * USER_HUD_LEN);
    if m.u8(state + PROMPT_SHOWN)? == 0 {
        return Ok(None);
    }
    let mut units = Vec::new();
    for n in 0..(PROMPT_ID - PROMPT_TEXT) / 2 {
        let unit = m.u16(state + PROMPT_TEXT + 2 * n)?;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Ok(Some(String::from_utf16_lossy(&units)))
}

fn tag(m: &dyn GuestMemory, definition: guest_layout::Datum, group: [u8; 4]) -> Result<Option<u32>, MemFault> {
    let Some(raw) = definition.get() else {
        return Ok(None);
    };
    Tags.get(m, DatumHandle(raw), GroupTag::from_chars(group))
}

/// The on-foot biped's sight point (`0xcafc0`); `None` for anything else.
fn eye(m: &dyn GuestMemory, unit: &ObjectView<'_, dyn GuestMemory + '_>) -> Result<Option<[f32; 3]>, MemFault> {
    if unit.kind()? != Some(ObjectKind::Biped) || unit.parent()?.is_some() {
        return Ok(None);
    }
    let Some(def) = tag(m, unit.definition()?, *b"unit")? else {
        return Ok(None);
    };
    let addr = unit.body().addr;
    let crouch = m.f32(addr + UNIT_CROUCH)?;
    let mut at = unit.transform()?.position;
    at[2] += (1.0 - crouch) * m.f32(def + BIPD_STANDING)? + crouch * m.f32(def + BIPD_CROUCHING)?;
    Ok(Some(at))
}

fn role(r: SeatRole) -> &'static str {
    match r {
        SeatRole::Driver => "driver",
        SeatRole::Gunner => "gunner",
        SeatRole::Passenger => "passenger",
    }
}

fn by_distance<T>(v: &mut [T], d: impl Fn(&T) -> f32) {
    v.sort_by(|a, b| d(a).total_cmp(&d(b)));
}

/// The answer over `m`.
pub fn view(m: &(dyn GuestMemory + '_), p: &InteractionParams) -> Result<InteractionReply, RpcError> {
    let user = p.user.unwrap_or(0);
    if user >= 4 {
        return Err(RpcError::new(code::INVALID_PARAMS, format!("user: {user} is not a local user (0 to 3)")));
    }
    let radius = p.radius.unwrap_or(InteractionParams::RADIUS);
    let mut reply = InteractionReply {
        user,
        unit: None,
        eye: None,
        aim: None,
        record: None,
        prompt: None,
        vehicles: Vec::new(),
        weapons: Vec::new(),
    };
    let Some(player) = sim_state::local_player(m, user).map_err(fault)? else {
        return Ok(reply);
    };
    let Some(unit_id) = player.unit(m).map_err(fault)?.get() else {
        return Ok(reply);
    };
    let Some(unit) = sim_state::object(m, sim_state::ObjectId(unit_id)).map_err(fault)? else {
        return Ok(reply);
    };
    reply.unit = Some(handle(unit_id));
    reply.record = read_record(m, user).map_err(fault)?;
    reply.prompt = prompt(m, user).map_err(fault)?;
    let aim = m.vec3(unit.body().addr + UNIT_AIM).map_err(fault)?;
    reply.aim = Some(aim);
    reply.eye = eye(m, &unit).map_err(fault)?;
    let origin = unit.transform().map_err(fault)?.position;
    let unit_velocity = unit.velocity().map_err(fault)?;
    let unit_sphere = unit.bounding_sphere().map_err(fault)?;

    // Riders by vehicle and seat.
    let mut riders = Vec::new();
    for o in sim_state::objects(m).map_err(fault)? {
        let o = o.map_err(fault)?;
        if let (Some(parent), Some(u)) = (o.parent().map_err(fault)?, o.as_unit().map_err(fault)?)
            && let Some(seat) = u.seat().map_err(fault)?
        {
            riders.push((parent.0, seat, o.id().0));
        }
    }

    for o in sim_state::objects(m).map_err(fault)? {
        let o = o.map_err(fault)?;
        if o.id().0 == unit_id || o.parent().map_err(fault)?.is_some() {
            continue;
        }
        let kind = o.kind().map_err(fault)?;
        if !matches!(kind, Some(ObjectKind::Vehicle | ObjectKind::Weapon)) {
            continue;
        }
        let at = o.transform().map_err(fault)?.position;
        let distance = length(sub(at, origin));
        if distance > radius {
            continue;
        }
        if kind == Some(ObjectKind::Weapon) {
            let sphere = o.bounding_sphere().map_err(fault)?;
            let mp = match tag(m, o.definition().map_err(fault)?, *b"weap").map_err(fault)? {
                Some(def) => m.u16(def + WEAP_MP_TYPE).map_err(fault)? != 0,
                None => false,
            };
            let reach = unit_sphere.radius + PICKUP_REACH + if mp { MP_REACH } else { 0.0 };
            let between = length(sub(sphere.center, unit_sphere.center));
            reply.weapons.push(WeaponReach {
                id: handle(o.id().0),
                distance: between,
                reach,
                in_reach: reach > between,
            });
            continue;
        }
        let Some(seats) = bots::vehicle::read::seats(m, DatumHandle(o.id().0)).map_err(fault)? else {
            continue;
        };
        let vehicle_velocity = o.velocity().map_err(fault)?;
        let seats = seats
            .iter()
            .enumerate()
            .map(|(i, s)| SeatGates {
                index: i as u16,
                role: role(s.role).to_owned(),
                rider: riders
                    .iter()
                    .find(|(v, seat, _)| *v == o.id().0 && *seat == i as i16)
                    .map(|(_, _, r)| handle(*r)),
                boards: s.boards,
                entries: match reply.eye {
                    Some(eye) => s
                        .entries
                        .iter()
                        .map(|e| entry_gate(eye, aim, unit_velocity, vehicle_velocity, e))
                        .collect(),
                    None => Vec::new(),
                },
            })
            .collect();
        reply.vehicles.push(VehicleGates { id: handle(o.id().0), distance, seats });
    }
    by_distance(&mut reply.vehicles, |v| v.distance);
    by_distance(&mut reply.weapons, |w| w.distance);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at: [f32; 3], forward: [f32; 3]) -> Entry {
        Entry {
            at,
            forward,
            radius: 1.25,
            facing: std::f32::consts::PI,
            look: 60f32.to_radians(),
            max_distance: 2.0,
        }
    }

    #[test]
    fn a_unit_facing_the_entry_point_within_its_radius_passes_every_test() {
        let e = entry([1.0, 0.0, 0.6], [1.0, 0.0, 0.0]);
        let g = entry_gate([0.0, 0.0, 0.6], [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3], &e);
        assert!(g.fails.is_empty(), "{g:?}");
        assert!((g.distance - 1.0).abs() < 1e-5);
        assert!(g.aim_angle.abs() < 1e-3);
    }

    #[test]
    fn facing_away_fails_the_aim_test_only() {
        // The ghost test of 2026-12-05: 1.44 from the entry point, aim 119
        // degrees off it, against a 60 degree limit.
        let e = entry([1.0, 0.0, 0.6], [1.0, 0.0, 0.0]);
        let aim = [119f32.to_radians().cos(), 119f32.to_radians().sin(), 0.0];
        let g = entry_gate([0.0, 0.0, 0.6], aim, [0.0; 3], [0.0; 3], &e);
        assert_eq!(g.fails, ["aim"]);
        assert!((g.aim_angle - 119.0).abs() < 0.01);
        assert!((g.aim_limit - 60.0).abs() < 1e-3);
    }

    #[test]
    fn too_far_too_fast_and_outside_a_narrow_cone_fail_their_tests() {
        let mut e = entry([2.0, 0.0, 0.6], [1.0, 0.0, 0.0]);
        e.facing = 30f32.to_radians();
        // Approached from behind the marker's forward: 180 - 0 = 180 > 30.
        let g = entry_gate([0.0, 0.0, 0.6], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0; 3], &e);
        assert_eq!(g.fails, ["distance", "cone", "speed"]);
        assert!((g.relative_speed - 3.0).abs() < 1e-5);
    }

    #[test]
    fn the_record_names_its_kind() {
        assert_eq!(record(0, 0, 0xe2e3_0071), None);
        let w = record(1, 1, 0xe2e3_0071).unwrap();
        assert_eq!((w.what.as_str(), w.detail, w.object.as_str()), ("weapon", 1, "0xe2e30071"));
        assert_eq!(record(7, 2, 1).unwrap().what, "weapon");
        let s = record(5, 0, 0xe2b6_0045).unwrap();
        assert_eq!((s.what.as_str(), s.detail), ("seat", 0));
        assert_eq!(record(8, 0, 1).unwrap().what, "other");
    }
}
