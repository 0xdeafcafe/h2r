//! The vehicle's phantom (`vehi +0x2f8`, `phantom_shapes[0]`) for the
//! points a writer wrote: what Halo 2's update casts a vehicle's ground
//! contacts and lift rays with (`sim_objects::vehicle_body`;
//! docs/engine/sim-objects/object-update-bodies-units.md, "The vehicle
//! body a definition needs").
//!
//! | Field | Written |
//! |---|---|
//! | `multisphere_count`, each set's `number_of_spheres` and spheres | one sphere per friction point, in their order, eight to a set (the first set's fields `sphere_<k>`, `w_sphere_<k>`, the others `multisphere_<n>`'s `sphere_<k>`, `sphere_radius_<k>`): physics creation builds the wheel phantom from them, and the friction loop reads point `i`'s contact from sphere `i` |
//! | `x0..z1` | the box around every sphere and every lift point's cube of half side its longest ray ([`lift_reach`]), so the ray stays inside at any lean (the box turns with the vehicle, the ray points down) |
//! | `flags` | bit 0 (the box is built, `0x205510`) when there is a sphere or a lift point; bit 1 the donor element's (it builds the box for a type the gate `0xf1320` holds) |
//!
//! The shape headers and pointers stay zero: the loader `0x205550` fills
//! them from `multisphere_count`. More spheres than four sets hold is an
//! error, as is a set the definition lacks.

use tags::defs::{Record, Val, default_record};

use super::{FourCC, block_def, def_of, elements, int};

/// The block.
pub(super) const PHANTOM_SHAPES: &str = "phantom_shapes";
/// The powered seats block (`unit +0x1b8`), which a hover vehicle's and a
/// flier's thrust and lift scale by.
pub(super) const POWERED_SEATS: &str = "unit.powered_seats";

/// Sets an element holds and spheres a set holds.
const SETS: usize = 4;
const SET_SPHERES: usize = 8;

/// Flags bit 0: the box phantom is built.
const HAS_BOX: i64 = 1;
/// Flags bit 1: the box is built even for a vehicle `0xf1320` holds.
const FORCE_BOX: i64 = 2;

/// The longest ray a lift point casts: `(1 + |bank_lift|) * (height +
/// radius)`. E: the hover loop casts straight down (`0x4687bc`) from the
/// point, `f * height + f * radius` long (`0x20631d..0x20634c`), `f = 1 +
/// bank_lift * c` with `c` clamped to -1..1, `bank_lift` the vehicle's
/// `anti_gravity_bank_lift` (`+0x2d8`), height and radius the point's
/// (`+0x10`, `+0x20`).
pub(super) fn lift_reach(bank_lift: f32, height: f32, radius: f32) -> f32 {
    (1.0 + bank_lift.abs()) * (height + radius)
}

/// The `phantom_shapes` block of one element for `spheres` and `lifts`
/// (module docs), its flag bit 1 from the donor's first element.
pub(super) fn block(donor: &Record, spheres: &[[f32; 4]], lifts: &[([f32; 3], f32)]) -> Result<Val, String> {
    let def = def_of(FourCC(*b"vehi"))?;
    let element_def = block_def(def, PHANTOM_SHAPES).ok_or("vehi has no phantom_shapes")?;
    if spheres.len() > SETS * SET_SPHERES {
        return Err(format!("{} friction points; the phantom holds {} spheres", spheres.len(), SETS * SET_SPHERES));
    }
    let mut r = default_record(element_def);
    let set = |r: &mut Record, field: &str, v: Val| r.set(field, v).map_err(|e| format!("phantom {field}: {e}"));
    let donor_flags = elements(donor.get(PHANTOM_SHAPES)).first().and_then(|e| match e.get("flags") {
        Some(Val::Flags(f)) => Some(i64::from(*f)),
        other => int(other),
    });
    let mut flags = donor_flags.unwrap_or(0) & FORCE_BOX;
    let groups: Vec<&[[f32; 4]]> = spheres.chunks(SET_SPHERES).collect();
    set(&mut r, "multisphere_count", Val::Int(groups.len() as i64))?;
    for (n, group) in groups.iter().enumerate() {
        let (count, centre, radius) = match n {
            0 => ("number_of_spheres".to_owned(), "sphere_".to_owned(), "w_sphere_".to_owned()),
            _ => (
                format!("multisphere_{n}.number_of_spheres"),
                format!("multisphere_{n}.sphere_"),
                format!("multisphere_{n}.sphere_radius_"),
            ),
        };
        set(&mut r, &count, Val::Int(group.len() as i64))?;
        for (k, s) in group.iter().enumerate() {
            set(&mut r, &format!("{centre}{k}"), Val::floats(&s[..3]))?;
            set(&mut r, &format!("{radius}{k}"), Val::Float(s[3]))?;
        }
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let extents = spheres.iter().map(|s| ([s[0], s[1], s[2]], s[3])).chain(lifts.iter().copied());
    for (c, reach) in extents {
        for a in 0..3 {
            lo[a] = lo[a].min(c[a] - reach);
            hi[a] = hi[a].max(c[a] + reach);
        }
    }
    if lo[0].is_finite() {
        flags |= HAS_BOX;
        for (a, axis) in ["x", "y", "z"].iter().enumerate() {
            set(&mut r, &format!("{axis}0"), Val::Float(lo[a]))?;
            set(&mut r, &format!("{axis}1"), Val::Float(hi[a]))?;
        }
    }
    let flags = Val::Flags(u32::try_from(flags).map_err(|_| "phantom flags".to_owned())?);
    set(&mut r, "flags", flags)?;
    Ok(Val::Block(vec![r]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(r: &Record, path: &str) -> Option<Val> {
        r.at(path).cloned()
    }

    fn only(v: &Val) -> &Record {
        match v {
            Val::Block(b) if b.len() == 1 => &b[0],
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_wheeled_vehicles_spheres_fill_sets_in_order_inside_the_box() {
        let def = def_of(FourCC(*b"vehi")).unwrap();
        let donor = default_record(def);
        let spheres: Vec<[f32; 4]> = (0..9).map(|i| [i as f32, 1.0, -2.0, 0.5]).collect();
        let v = block(&donor, &spheres, &[]).unwrap();
        let r = only(&v);
        assert_eq!(word(r, "multisphere_count"), Some(Val::Int(2)));
        assert_eq!(word(r, "number_of_spheres"), Some(Val::Int(8)));
        assert_eq!(word(r, "multisphere_1.number_of_spheres"), Some(Val::Int(1)));
        assert_eq!(word(r, "sphere_3"), Some(Val::floats(&[3.0, 1.0, -2.0])));
        assert_eq!(word(r, "w_sphere_3"), Some(Val::Float(0.5)));
        assert_eq!(word(r, "multisphere_1.sphere_0"), Some(Val::floats(&[8.0, 1.0, -2.0])));
        assert_eq!(word(r, "multisphere_1.sphere_radius_0"), Some(Val::Float(0.5)));
        assert_eq!((word(r, "x0"), word(r, "x1")), (Some(Val::Float(-0.5)), Some(Val::Float(8.5))));
        assert_eq!((word(r, "z0"), word(r, "z1")), (Some(Val::Float(-2.5)), Some(Val::Float(-1.5))));
        assert_eq!(word(r, "flags"), Some(Val::Flags(1)));
        let too_many: Vec<[f32; 4]> = (0..33).map(|_| [0.0, 0.0, 0.0, 1.0]).collect();
        assert!(block(&donor, &too_many, &[]).is_err());
    }

    #[test]
    fn a_hover_vehicles_box_holds_each_lift_ray_and_keeps_the_donors_force_bit() {
        let def = def_of(FourCC(*b"vehi")).unwrap();
        let element_def = block_def(def, PHANTOM_SHAPES).unwrap();
        let mut donor = default_record(def);
        let mut e = default_record(element_def);
        e.set("flags", Val::Flags(3)).unwrap();
        donor.set(PHANTOM_SHAPES, Val::Block(vec![e])).unwrap();
        // The retail ghost's back point: height 0.5, radius 0.2, bank lift 0.7.
        let reach = lift_reach(0.7, 0.5, 0.2);
        assert!((reach - 1.19).abs() < 1e-5, "{reach}");
        let v = block(&donor, &[], &[([-1.0, 0.0, 0.2], reach)]).unwrap();
        let r = only(&v);
        assert_eq!(word(r, "multisphere_count"), Some(Val::Int(0)));
        assert_eq!(word(r, "flags"), Some(Val::Flags(3)));
        assert_eq!(word(r, "z0"), Some(Val::Float(0.2 - reach)));
        // No points (a flier on its own drive): no box, no spheres.
        let none = block(&default_record(def), &[], &[]).unwrap();
        assert_eq!(word(only(&none), "flags"), Some(Val::Flags(0)));
    }
}
