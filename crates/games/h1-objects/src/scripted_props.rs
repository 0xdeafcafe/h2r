//! Native object kinds and Halo 1 physics for the campaign's scripted props.

use h1_map::{H1Map, Tag};
use map::build::Block;

use crate::h1::{self, Physics};
use crate::rebuild::{self, BodyWords, MassProperties, SphereSpec};
use crate::{Error, Result};

/// These Halo 1 tags are vehicles in the palette, but have no seats and
/// their scripts address them as generic objects. Halo 2 places the ring
/// as scenery in 00a and its movable crates as blocs in campaign.
pub fn replacement_group(path: &str) -> Option<[u8; 4]> {
    match path {
        "scenery\\halo\\halo" => Some(*b"scen"),
        "cinematics\\props\\b30_falling_box" => Some(*b"bloc"),
        _ => None,
    }
}

/// Crate motion and size from 05a's Covenant crate-space rigid body.
pub(crate) const CRATE_BODY: BodyWords = BodyWords {
    flags: 0,
    motion: 2,
    word_1e: 4,
};

/// A machine forces keyframing at creation (0x1cf19c). A vehicle
/// (0x1d5747) takes the motion from each body. Motion 4 maps to Havok 6,
/// which leaves the animation in control of the node at 0x1d3a89.
pub(crate) const SEAT_BODY: BodyWords = BodyWords {
    motion: 4,
    ..rebuild::DEVICE_BODY
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptedVehicle {
    /// A fixed seat used by unit_open and vehicle_load_magic.
    Seat,
    /// A flier driven by recorded controls or a scripted animation.
    Flyer,
}

const CRYOTUBE: &str = r"levels\a10\devices\cryotube\cryotube";

/// The Xbox A10 tube shares a render model with the background machines.
/// Only its finest geometry includes a static occupant. The player's
/// vehicle has a real rider, so use the authored empty tube at every LOD.
/// Leave replacement models alone unless the two sections have the same
/// frame, lid and glass and the extra part is the cyborg's armor.
pub(crate) fn player_tube(
    map: &H1Map,
    name: &str,
    model: &mut h1_assets::models::h1::Model,
) -> bool {
    if name != CRYOTUBE || map.header().name != "a10" || map.version() != h1_map::Version::Xbox {
        return false;
    }
    let [region] = model.regions.as_mut_slice() else {
        return false;
    };
    let [perm] = region.permutations.as_mut_slice() else {
        return false;
    };
    let [occupied, empty] = model.geometries.as_slice() else {
        return false;
    };
    if perm.lods != [1, 1, 1, 1, 0] || occupied.parts.len() != 5 || empty.parts.len() != 4 {
        return false;
    }
    if !occupied.parts.iter().zip(&empty.parts).all(|(a, b)| {
        a.shader == b.shader && a.vertices.len() == b.vertices.len() && a.strip == b.strip
    }) {
        return false;
    }
    let armor = occupied.parts[4].shader;
    let Some(shader) = model.shaders.get(armor as usize) else {
        return false;
    };
    if empty.parts.iter().any(|p| p.shader == armor)
        || !map.tag(shader.tag).is_ok_and(|t| {
            t.group == h1_map::Group::new(b"soso") && t.name == r"characters\cyborg\shaders\armor"
        })
    {
        return false;
    }
    perm.lods.fill(1);
    true
}

impl ScriptedVehicle {
    pub(crate) fn of(path: &str) -> Option<Self> {
        match path {
            CRYOTUBE
            | "levels\\a10\\devices\\chairs\\chair pilot\\chair pilot"
            | "levels\\a10\\devices\\chairs\\chair pod\\chair pod"
            | "vehicles\\lifepod_docked\\lifepod_docked" => Some(Self::Seat),
            "vehicles\\fighterbomber\\fighterbomber"
            | "vehicles\\lifepod\\lifepod"
            | "vehicles\\lifepod_entry\\lifepod_entry"
            | "scenery\\vehicles\\lifepod_atmosphere_entry\\lifepod_atmosphere_entry" => {
                Some(Self::Flyer)
            }
            _ => None,
        }
    }

    pub(crate) fn flight_tuning(self, b: &[u8]) -> Option<[f32; 11]> {
        if self != Self::Flyer {
            return None;
        }
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().expect("vehicle root"));
        let rate = crate::convert::TICKS_PER_SECOND;
        // Halo 2 reads signed forward/reverse limits and slide limits at
        // 0x000f32f5..0x000f3315 and their accelerations at
        // 0x000f3562..0x000f357c. The axis limits are positive magnitudes.
        // Halo 1 gives distances per tick and changes of speed per tick.
        // Turn angles and rates use the same degree fields (0x000eef80).
        Some([
            f(0x2f8) * rate,
            f(0x2fc) * rate,
            f(0x300) * rate * rate,
            f(0x304) * rate * rate,
            f(0x308),
            f(0x30c),
            f(0x314),
            f(0x330) * rate,
            f(0x334) * rate,
            f(0x338) * rate * rate,
            f(0x33c) * rate * rate,
        ])
    }
}

pub(crate) fn mass_properties(h1: &H1Map, tag: &Tag) -> Result<(Physics, MassProperties)> {
    let physics = Physics::read(h1, tag)?;
    let root = h1::tag_bytes(h1, tag, b"phys", h1::PHYS_SIZE)?;
    // Halo 1 stores its tensor and inverse in that order. Both retail
    // flyer pairs store symmetric matrices that multiply to identity.
    let matrices = h1::elements(h1, root, 0x5c, 0x24)?;
    let tensor = matrices
        .first()
        .ok_or_else(|| Error::Invalid(format!("{}: no inertia tensor", tag.name)))?;
    let inertia = std::array::from_fn(|row| {
        std::array::from_fn(|col| {
            let at = (row * 3 + col) * 4;
            f32::from_le_bytes(tensor[at..at + 4].try_into().expect("inertia word"))
        })
    });
    let mass = MassProperties {
        centre: physics.center_of_mass,
        inertia,
    };
    Ok((physics, mass))
}

/// The fighterbomber has no coll. Its 18 source mass points give it
/// native Havok spheres on the fuselage and wings, in the model's rest
/// pose. The compound body has the source's total mass and inertia.
pub(crate) fn mass_point_physics(
    model: &h1_assets::models::h1::Model,
    physics: &Physics,
    mass: &MassProperties,
) -> Result<Block> {
    use crate::physics::Transform;

    let world = h1_assets::models::mode::world_transforms(
        &model
            .nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect::<Vec<_>>(),
    );
    let spheres = physics
        .mass_points
        .iter()
        .filter(|p| p.radius.is_finite() && p.radius > 0.0)
        .map(|p| {
            let (r, t) = world
                .get(p.model_node as usize)
                .copied()
                .unwrap_or((Transform::IDENTITY.r, Transform::IDENTITY.t));
            SphereSpec {
                centre: Transform { r, t }.point(p.position),
                radius: p.radius,
                mass: p.mass,
            }
        })
        .collect::<Vec<_>>();
    rebuild::compound_sphere_physics(&spheres, physics.mass, *mass, "hard_metal_thin_hum")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the Halo 1 disc ($H1_ISO)"]
    fn player_tube_requires_the_authored_empty_section_and_armor() {
        use h1_assets::models::h1::Model;
        use std::{fs::File, io::BufReader};

        let path = std::env::var("H1_ISO")
            .unwrap_or_else(|_| format!("{}/../../../disc/halo1.iso", env!("CARGO_MANIFEST_DIR")));
        let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
        let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
        let map = disc.read_map(&mut iso, "a10").unwrap();
        let source = map.find(h1_map::Group::new(b"mode"), CRYOTUBE).unwrap();
        let original = Model::read(&map, source.data_address).unwrap();
        let unchanged = |name: &str, mut model: Model| {
            let before = model.clone();
            assert!(!player_tube(&map, name, &mut model));
            assert_eq!(model, before);
        };
        unchanged("replacement", original.clone());
        let mut changed = original.clone();
        changed.regions[0].permutations[0].lods[0] = 0;
        unchanged(CRYOTUBE, changed);
        let mut changed = original.clone();
        changed.geometries[1].parts[0].strip.reverse();
        unchanged(CRYOTUBE, changed);
        let mut changed = original.clone();
        let armor = changed.geometries[0].parts[4].shader;
        changed.shaders[armor as usize] = changed.shaders[0];
        unchanged(CRYOTUBE, changed);

        let mut player = original.clone();
        assert!(player_tube(&map, CRYOTUBE, &mut player));
        let mut expected = original;
        expected.regions[0].permutations[0].lods = [1; 5];
        assert_eq!(player, expected);
    }

    #[test]
    fn recorded_aircraft_keep_the_source_axes_and_rates() {
        let mut bytes = vec![0; 0x340];
        for (offset, value) in [
            (0x2f8, 0.5f32),
            (0x300, 0.05),
            (0x308, 30.0),
            (0x30c, -30.0),
            (0x330, 0.1),
        ] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let tuning = ScriptedVehicle::Flyer.flight_tuning(&bytes).unwrap();
        assert_eq!(
            [tuning[0], tuning[2], tuning[4], tuning[5], tuning[7]],
            [15.0, 45.0, 30.0, -30.0, 3.0]
        );
        assert!(ScriptedVehicle::Seat.flight_tuning(&bytes).is_none());
    }
}
