//! What a Halo 3 biped, crate, scenery, machine, weapon or equipment floats on (docs/games/h3/objects.md,
//! "Buoyancy"): the object header's `water_density` class (`+0x1b`, the same
//! byte on every object group, V: `h3_map` `defs/*.txt`), the heaviest rigid
//! body of its physics model (or, with none, the cube inscribed in its
//! bounding sphere) and the water's drag, written into the engine extension
//! area of the converted `bipd`, `bloc`, `scen`, `mach`, `weap` or `eqip`.
//!
//! The class is read as Halo 3 reads it ([`crate::vehicles::water_class_value`]):
//!
//! | Class | Name | Density against water's |
//! |---|---|---|
//! | 0 | `default` | the water's `floater` value |
//! | 1 | `super_floater` | `super floater` |
//! | 2 | `floater` | `floater` |
//! | 3 | `neutral` | `neutral` |
//! | 4 | `sinker` | `sinker` |
//! | 5 | `super_sinker` | `super sinker` |
//! | 6 | `none` | no values: the engine gives the object no lift |
//!
//! A living biped whose class is `default` is a super sinker in Halo 3 and
//! its body a floater once dead. One definition holds one density, so here it
//! has no lift and no drag alive or dead ([`no_drag`]).
//!
//! Halo 3's physics model gives a mass; an object with none takes a mass of
//! 1 (a mass cancels out of the buoyancy step).

use std::io::{Read, Seek};

use h3_map::TagId as H3Id;
use h3_map::resource::MapSet;
use tags::defs::{Record, Val};

use crate::vehicles::{Unset, Water, WaterBody, physics_water, water_of};
use crate::{Result, invalid};

/// The object header's `water_density` byte.
pub const CLASS_AT: usize = 0x1b;
/// The class `none`.
pub const CLASS_NONE: i64 = 6;
/// The extension's `h3_water_flags` bit: the values are set.
pub const BUOYANT: u32 = 1;

/// The class of an object tag's bytes.
pub fn class_of(bytes: &[u8]) -> i64 {
    bytes.get(CLASS_AT).copied().map_or(0, i64::from)
}

/// The cube inscribed in a bounding sphere of `radius` at `offset`, mass 1,
/// as the engine's neutral default boxes an object
/// (`sim_objects::object_floats::neutral`).
pub fn cube(radius: f32, offset: [f32; 3]) -> WaterBody {
    let radius = if radius.is_finite() && radius > 0.0 { radius } else { 0.5 };
    let half = radius / 3.0f32.sqrt();
    WaterBody { min: offset.map(|c| c - half), max: offset.map(|c| c + half), center_of_mass: offset, mass: 1.0 }
}

/// What an object floats on, with what it leaves out: `class` (the
/// header's), the Halo 3 physics model `physics` (its heaviest body's box,
/// centre of mass and mass), else the cube of the bounding sphere
/// (`radius`, `offset`). The reasons a class gives no values (or a fallback
/// was taken) are the second value.
pub fn water<R: Read + Seek>(
    set: &mut MapSet<R>,
    class: i64,
    is_biped: bool,
    physics: Option<H3Id>,
    radius: f32,
    offset: [f32; 3],
) -> (Option<Water>, Vec<String>) {
    let mut why = Vec::new();
    if class == CLASS_NONE {
        why.push("water density class none: no lift (by design: Halo 3 gives an object of class none no buoyancy either, so it takes none here)".to_owned());
        return (None, why);
    }
    let body = match physics.map(|p| physics_water(&mut set.main, p)) {
        Some(Ok(Some(b))) => b,
        Some(Err(e)) => {
            why.push(format!("the physics model's water fields: {e}: the water box is the cube of the bounding sphere"));
            cube(radius, offset)
        }
        // A model with no body with a mass (a kinematic lift, a pad) has no
        // mass for the step to read; the cube is the box and a mass cancels
        // out, so nothing is lost and nothing is said.
        Some(Ok(None)) | None => cube(radius, offset),
    };
    if is_biped && class == 0 {
        return (no_drag(&body), why);
    }
    let materials = match crate::materials::read_globals(&mut set.main) {
        Ok(m) => m,
        Err(e) => {
            why.push(format!("the global materials: {e}"));
            return (None, why);
        }
    };
    let Some(drag) = crate::materials::water_drag(&materials) else {
        why.push("no global material is a water with a drag".to_owned());
        return (None, why);
    };
    let water = water_of(class, Unset::Floats, &body, &drag);
    if water.is_none() {
        why.push(format!("water density class {class} gives no floating density, or the water box has no height"));
    }
    (water, why)
}

/// The water density of a body that never floats: so far over
/// water's that it has no lift (`sim_objects::object_floats::NO_LIFT_DENSITY`).
pub const NO_LIFT_DENSITY: f32 = 1000.0;

/// No lift (the density of [`NO_LIFT_DENSITY`]) and no drag: what a biped of
/// class `default` gets. `None` when the box has no height or the body no
/// mass.
pub fn no_drag(body: &WaterBody) -> Option<Water> {
    (body.max[2] > body.min[2] && body.mass > 0.0).then_some(Water {
        density: NO_LIFT_DENSITY,
        drag: [0.0; 3],
        min: body.min,
        max: body.max,
        center_of_mass: body.center_of_mass,
        mass: body.mass,
    })
}

/// Writes the extension area's water fields and the `buoyant` bit into a
/// `bipd`, `bloc`, `scen`, `mach`, `weap` or `eqip` record.
pub fn write_area(r: &mut Record, w: &Water) -> Result<()> {
    let mut put = |path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("{path}: {e}")));
    put("water_density", Val::Float(w.density))?;
    put("water_drag", Val::floats(&w.drag))?;
    put("water_box_min", Val::floats(&w.min))?;
    put("water_box_max", Val::floats(&w.max))?;
    put("water_center_of_mass", Val::floats(&w.center_of_mass))?;
    put("water_mass", Val::Float(w.mass))?;
    put("h3_water_flags", Val::Flags(BUOYANT))
}

/// The loss line for the water values written.
pub fn written(w: &Water) -> String {
    format!(
        "water values kept in the engine extension for the buoyancy step: density {} against water's, mass {}, box {:?} to {:?} (by design: nothing is lost, Halo 2's tag has no water fields so the engine extension holds them)",
        w.density, w.mass, w.min, w.max
    )
}
