//! Type 1, wheeled (a jeep): the friction points (`vehi +0x2f0`,
//! docs/games/h3/vehicles.md, `FRICTION_FIELDS`) from the vehicle's own
//! ground points.
//!
//! | Field | From |
//! |---|---|
//! | count, order | the own points the engine drives or the steering turns ([`ground`]; a Halo 1 body mass point, neither, is the Havok hull's to answer), paired by position: left and right alternating, front to back ([`order`]) |
//! | `marker_name` | a marker per point on node 0 at its place, rotated from its forward and up ([`super::Marker`]) |
//! | `radius` | the own point's; `damaged_contact_radius` the donor point's in the same ratio |
//! | `flags` | powered, and front or rear turning, from the own point (a steering point ahead of the points' middle turns as a front wheel); the hand brake bit the donor point's |
//! | the tuning (`fraction_of_total_mass`, contact type, slip, braking, hand brake, material) | the donor's matching point ([`matching`]); the mass fractions scaled to sum as the donor's |
//! | `region_name`, `region_index`, `destroyed_model_state` | none: a donor's region is not on the vehicle's model |
//! | the wheel phantom (`phantom_shapes[0]`) | one sphere per point, in the written order, at the own point's place and radius ([`super::phantom`]): Halo 2 reads point `i`'s ground contact from sphere `i` |
//!
//! More than [`MAX_POINTS`] own points is an error naming the vehicle.

use tags::defs::{Record, Str, Val};
use tags::facets::{DrivePoint, OwnDrive};

use super::{Marker, Points, float, in_node_zero, marker_rotation};

/// The block.
pub(super) const FRICTION_POINTS: &str = "friction_points";

/// Friction point flags (`vehi +0x2f0 +0x4`).
const GETS_DAMAGE_FROM_REGION: u32 = 1 << 0;
pub(super) const POWERED: u32 = 1 << 1;
pub(super) const FRONT_TURNING: u32 = 1 << 2;
pub(super) const REAR_TURNING: u32 = 1 << 3;
const CAN_BE_DESTROYED: u32 = 1 << 5;
/// The bits a point takes from its own point or that name a region.
const OWN_BITS: u32 = GETS_DAMAGE_FROM_REGION | POWERED | FRONT_TURNING | REAR_TURNING | CAN_BE_DESTROYED;

/// The most friction points Halo 2 runs: its friction loop has results for
/// sixteen (`0x206786..0x20679b`, `sim_objects::vehicle_body`).
pub(super) const MAX_POINTS: usize = 16;

/// The marker the `i`th written point names.
pub(super) fn marker_name(i: usize) -> String {
    format!("drive_point_{i}")
}

/// The own points' indices in the written order: those on the left
/// (`+y`, the centre line too) and those on the right, each front to back
/// (`+x` first), alternating left and right from the front; a side with
/// more points ends the list.
pub(super) fn order(points: &[DrivePoint]) -> Vec<usize> {
    let front_first = |a: &usize, b: &usize| points[*b].position[0].total_cmp(&points[*a].position[0]);
    let mut left: Vec<usize> = (0..points.len()).filter(|&i| points[i].position[1] >= 0.0).collect();
    let mut right: Vec<usize> = (0..points.len()).filter(|&i| points[i].position[1] < 0.0).collect();
    left.sort_by(front_first);
    right.sort_by(front_first);
    let mut out = Vec::with_capacity(points.len());
    for i in 0..left.len().max(right.len()) {
        out.extend(left.get(i));
        out.extend(right.get(i));
    }
    out
}

fn flags(r: &Record) -> u32 {
    match r.get("flags") {
        Some(Val::Flags(f)) => *f,
        _ => 0,
    }
}

/// The donor point each written point takes its tuning from: a point
/// ahead of the own points' middle takes the donor's front points (those
/// that turn as front wheels), one behind it the others, the nth of its
/// half the donor's nth of that half (cycling); a donor with no point of
/// a half gives its points in order.
pub(super) fn matching(donor: &[Record], own: &[DrivePoint], order: &[usize]) -> Vec<usize> {
    let (lo, hi) = own.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
        (lo.min(p.position[0]), hi.max(p.position[0]))
    });
    let middle = (lo + hi) / 2.0;
    let front: Vec<usize> = (0..donor.len()).filter(|&i| flags(&donor[i]) & FRONT_TURNING != 0).collect();
    let rear: Vec<usize> = (0..donor.len()).filter(|&i| flags(&donor[i]) & FRONT_TURNING == 0).collect();
    let (mut nf, mut nr) = (0, 0);
    order
        .iter()
        .enumerate()
        .map(|(at, &i)| {
            let ahead = own[i].position[0] >= middle;
            let (half, n) = if ahead { (&front, &mut nf) } else { (&rear, &mut nr) };
            let pick = if half.is_empty() { at % donor.len() } else { half[*n % half.len()] };
            *n += 1;
            pick
        })
        .collect()
}

/// The own points that get friction points: those the engine drives or
/// the steering turns, none that lifts. A point that is neither (a Halo 1
/// body mass point) is where the hull meets the ground, which the Havok
/// body answers on Halo 2's update.
pub(super) fn ground(own: &OwnDrive) -> OwnDrive {
    let points = own.points.iter().filter(|p| !p.lifts && (p.powered || p.steers)).cloned().collect();
    OwnDrive { points, ..own.clone() }
}

/// The friction points and their markers (module docs), for the own
/// [`ground`] points.
pub(super) fn points(donor: &Record, own: &OwnDrive, t0: &[f32; 3], q0: &[f32; 4]) -> Result<Points, String> {
    write(donor, &ground(own), t0, q0)
}

/// [`points`] for every point of `own`.
pub(super) fn write(donor: &Record, own: &OwnDrive, t0: &[f32; 3], q0: &[f32; 4]) -> Result<Points, String> {
    let donor_points: &[Record] = match donor.get(FRICTION_POINTS) {
        Some(Val::Block(b)) if !b.is_empty() => b,
        _ => return Err("the donor has no friction points".into()),
    };
    if own.points.is_empty() {
        return Err("it has no ground points of its own".into());
    }
    if own.points.len() > MAX_POINTS {
        return Err(format!(
            "it has {} ground points; Halo 2's friction loop has results for {MAX_POINTS} (0x206786)",
            own.points.len()
        ));
    }
    let order = order(&own.points);
    let pick = matching(donor_points, &own.points, &order);
    let (lo, hi) = own.points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
        (lo.min(p.position[0]), hi.max(p.position[0]))
    });
    let middle = (lo + hi) / 2.0;
    let fraction = |r: &Record| float(r.get("fraction_of_total_mass")).unwrap_or(0.0);
    let donor_total: f32 = donor_points.iter().map(fraction).sum();
    let picked_total: f32 = pick.iter().map(|&d| fraction(&donor_points[d])).sum();
    let share = if picked_total > 0.0 { donor_total / picked_total } else { 1.0 };
    let mut blocks = Vec::with_capacity(order.len());
    let mut markers = Vec::with_capacity(order.len());
    let mut spheres = Vec::with_capacity(order.len());
    for (at, (&i, &d)) in order.iter().zip(&pick).enumerate() {
        let p = &own.points[i];
        let from = &donor_points[d];
        let name = marker_name(at);
        let mut r = from.clone();
        let mut bits = flags(from) & !OWN_BITS;
        if p.powered {
            bits |= POWERED;
        }
        if p.steers {
            bits |= if p.position[0] >= middle { FRONT_TURNING } else { REAR_TURNING };
        }
        let damaged = match (float(from.get("damaged_contact_radius")), float(from.get("radius"))) {
            (Some(dr), Some(r)) if r > 0.0 => dr * p.radius / r,
            _ => p.radius,
        };
        let set = |r: &mut Record, field: &str, v: Val| r.set(field, v).map_err(|e| format!("friction point {at}: {field}: {e}"));
        set(&mut r, "marker_name", Val::String(Str::Text(name.clone())))?;
        set(&mut r, "flags", Val::Flags(bits))?;
        set(&mut r, "fraction_of_total_mass", Val::Float(fraction(from) * share))?;
        set(&mut r, "radius", Val::Float(p.radius))?;
        set(&mut r, "damaged_contact_radius", Val::Float(damaged))?;
        set(&mut r, "region_name", Val::String(Str::Null))?;
        set(&mut r, "region_index", Val::Int(-1))?;
        set(&mut r, "destroyed_model_state", Val::Enum(0))?;
        blocks.push(r);
        markers.push(Marker {
            name,
            translation: in_node_zero(p.position, t0, q0),
            rotation: marker_rotation(p.forward, p.up, q0),
        });
        spheres.push([p.position[0], p.position[1], p.position[2], p.radius]);
    }
    Ok(Points { fields: vec![(FRICTION_POINTS.to_owned(), Val::Block(blocks))], markers, spheres, lifts: Vec::new() })
}
