//! Types 2 to 5, the boat, plane (a dropship, the Hornet), hover (an alien
//! scout) and flying (an alien fighter): the anti-gravity points
//! (`vehi +0x2e8`) from the vehicle's own lift points, and the friction
//! points from its own ground points. A donor with neither (Halo 2's
//! Banshee) gets both blocks empty: its drive holds itself up.
//!
//! | Field | From |
//! |---|---|
//! | count, order | one per own lifting point (each own point when none lifts), in the own order, when the donor has anti-gravity points; none when it has none (its drive holds itself up otherwise) |
//! | `marker_name` | a marker per point on node 0 at its place (`lift_point_<n>`, [`super::Marker`]) |
//! | `radius` | the own point's |
//! | the tuning (strength, offset, height, damping, normal, lift errors) | the donor's nth point, cycling |
//! | `hover_point_flags`, damage region | the donor point's flags less the region bit; no region (a donor's region is not on the vehicle's model) |
//! | the friction points | the own powered points that do not lift, as the tread writer writes them ([`super::tread::points`]), when the donor has friction points; else none |
//! | the phantom (`phantom_shapes[0]`) | the box around every lift point's longest ray and every friction point's sphere, the spheres in the friction points' order ([`super::phantom`]): Halo 2 casts the lift rays in the box and lifts no point without it |

use tags::defs::{Record, Str, Val};
use tags::facets::{DrivePoint, OwnDrive};

use super::wheeled::FRICTION_POINTS;
use super::{Marker, Points, elements, float, in_node_zero, marker_rotation, phantom, tread};

/// The block.
pub(super) const ANTI_GRAVITY_POINTS: &str = "anti_gravity_points";

/// `hover_point_flags` bit 0: gets damage from its region.
const GETS_DAMAGE_FROM_REGION: u32 = 1;

/// The marker the `i`th written lift point names.
pub(super) fn marker_name(i: usize) -> String {
    format!("lift_point_{i}")
}

/// The anti-gravity and friction points and their markers (module docs).
pub(super) fn points(donor: &Record, own: &OwnDrive, t0: &[f32; 3], q0: &[f32; 4]) -> Result<Points, String> {
    if own.points.is_empty() {
        return Err("it has no points of its own".into());
    }
    let donor_lifts = elements(donor.get(ANTI_GRAVITY_POINTS));
    let mut lifting: Vec<&DrivePoint> = own.points.iter().filter(|p| p.lifts).collect();
    if lifting.is_empty() {
        lifting = own.points.iter().collect();
    }
    let mut blocks = Vec::new();
    let mut markers = Vec::new();
    let mut lifts = Vec::new();
    // The donor's bank lift, which the drive span copies: every lift ray is
    // that much longer at a full lean.
    let bank_lift = float(donor.get("anti_gravity_bank_lift")).unwrap_or(0.0);
    if !donor_lifts.is_empty() {
        for (at, p) in lifting.iter().enumerate() {
            let from = &donor_lifts[at % donor_lifts.len()];
            let name = marker_name(at);
            let mut r = from.clone();
            let bits = match from.get("hover_point_flags") {
                Some(Val::Flags(f)) => *f & !GETS_DAMAGE_FROM_REGION,
                _ => 0,
            };
            let set = |r: &mut Record, field: &str, v: Val| {
                r.set(field, v).map_err(|e| format!("anti-gravity point {at}: {field}: {e}"))
            };
            set(&mut r, "marker_name", Val::String(Str::Text(name.clone())))?;
            set(&mut r, "hover_point_flags", Val::Flags(bits))?;
            set(&mut r, "radius", Val::Float(p.radius))?;
            set(&mut r, "damage_region_index", Val::Int(-1))?;
            set(&mut r, "damage_source_region_name", Val::String(Str::Null))?;
            let height = float(r.get("antigrav_height")).unwrap_or(0.0);
            lifts.push((p.position, phantom::lift_reach(bank_lift, height, p.radius)));
            blocks.push(r);
            markers.push(Marker {
                name,
                translation: in_node_zero(p.position, t0, q0),
                rotation: marker_rotation(p.forward, p.up, q0),
            });
        }
    }
    let mut fields = vec![(ANTI_GRAVITY_POINTS.to_owned(), Val::Block(blocks))];
    let mut spheres = Vec::new();
    let ground: Vec<DrivePoint> = own.points.iter().filter(|p| p.powered && !p.lifts).cloned().collect();
    if !ground.is_empty() && !elements(donor.get(FRICTION_POINTS)).is_empty() {
        let on_ground = OwnDrive { points: ground, ..own.clone() };
        let written = tread::points(donor, &on_ground, t0, q0)?;
        fields.extend(written.fields);
        markers.extend(written.markers);
        spheres = written.spheres;
    } else {
        fields.push((FRICTION_POINTS.to_owned(), Val::Block(Vec::new())));
    }
    Ok(Points { fields, markers, spheres, lifts })
}
