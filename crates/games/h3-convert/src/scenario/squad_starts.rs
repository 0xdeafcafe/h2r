//! Where a mission's squads start, for what Halo 2's squads can not say: a
//! start that stands on an object of the level, and one that is an empty
//! vehicle (docs/games/h3/missions.md).

use h3_map::tag::Struct;

use super::{BLOCKS, Object, Placement};
use crate::flocks::ObjectFrame;

/// The block of a placement that is a squad's empty vehicle. Its index is
/// its row in [`rides`].
pub const RIDES: &str = "squad_vehicles";

/// The object name the vehicle of row `index` of [`rides`] is given.
pub fn ride_name(index: usize) -> String {
    format!("squad_vehicle{index:03}")
}

/// A start with a vehicle and nobody in it. Halo 2 places nothing there, so
/// the vehicle is placed like any other of the level's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ride {
    /// The rows of its squad, its fireteam and itself.
    pub at: [usize; 3],
    /// Its row in the vehicle palette.
    pub vehicle: usize,
    pub position: [f32; 3],
    /// Yaw, pitch and roll, radians.
    pub rotation: [f32; 3],
    pub bsp: i16,
    /// The difficulties it is on, all of them for none.
    pub place_on: u16,
    /// The string ID of the vehicle's variant.
    pub variant: u32,
    /// The squad comes as the level starts.
    pub at_start: bool,
}

fn rows<'a>(s: &'a Struct, block: &str) -> &'a [Struct] {
    s.block(block).unwrap_or_default()
}

fn int(s: &Struct, field: &str) -> i64 {
    s.int(field).unwrap_or(-1)
}

fn floats<const N: usize>(s: &Struct, field: &str) -> [f32; N] {
    s.floats(field).and_then(|f| f.try_into().ok()).unwrap_or([0.0; N])
}

/// Where a start stands in the world and the way it looks, yaw and pitch.
/// `None` for one that rides a giant, which has no place of its own.
pub fn stands(scenario: &Struct, start: &Struct) -> Option<([f32; 3], [f32; 2])> {
    let (position, facing) = (floats(start, "position"), floats(start, "facing"));
    let Ok(frame) = usize::try_from(int(start, "reference_frame_index")) else { return Some((position, facing)) };
    let id = rows(scenario, "reference_frames").get(frame)?.int("unique_id")?;
    let blocks = BLOCKS.iter().filter(|(block, ..)| *block != "giants");
    let object = blocks.flat_map(|(block, ..)| rows(scenario, block)).find(|p| p.int("unique_id") == Some(id))?;
    let on = ObjectFrame { position: floats(object, "position"), rotation: floats(object, "rotation"), moves: true };
    let [yaw, pitch]: [f32; 2] = facing;
    let way = on.vector([yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin()]);
    Some((on.point(position), [way[1].atan2(way[0]), way[2].clamp(-1.0, 1.0).asin()]))
}

/// Every empty vehicle the mission's squads start with.
pub fn rides(scenario: &Struct) -> Vec<Ride> {
    let mut out = Vec::new();
    for (i, squad) in rows(scenario, "squads").iter().enumerate() {
        for (j, team) in rows(squad, "fire_teams").iter().enumerate() {
            for (k, start) in rows(team, "starting_locations").iter().enumerate() {
                let own = |field| Some(int(start, field)).filter(|&i| i != -1).unwrap_or_else(|| int(team, field));
                if own("character_type_index") != -1 {
                    continue;
                }
                let Ok(vehicle) = usize::try_from(own("vehicle_type_index")) else { continue };
                let Some((position, [yaw, pitch])) = stands(scenario, start) else { continue };
                let variant = [start, team].map(|row| row.int("vehicle_variant_name").unwrap_or(0) as u32);
                out.push(Ride {
                    at: [i, j, k],
                    vehicle,
                    position,
                    rotation: [yaw, pitch, floats::<1>(start, "roll")[0]],
                    bsp: int(start, "bsp_index") as i16,
                    place_on: int(start, "place_on").max(0) as u16 & 0xf,
                    variant: variant.into_iter().find(|&v| v != 0).unwrap_or(0),
                    at_start: int(squad, "flags").max(0) & (1 << 4) != 0,
                });
            }
        }
    }
    out
}

/// The placements of [`rides`], for [`super::Source::placements`]. `vehicles`
/// is the tag of each row of the vehicle palette. One whose squad a script
/// brings waits for it.
pub fn ride_placements(scenario: &Struct, vehicles: &[Option<Object>]) -> Vec<Placement> {
    let place = |(index, ride): (usize, Ride)| Placement {
        block: RIDES,
        index,
        object: vehicles.get(ride.vehicle).cloned().flatten(),
        position: ride.position,
        rotation: ride.rotation,
        bsp: ride.bsp,
        scale: 1.0,
        flags: u32::from(!ride.at_start),
        groups: [-1, -1],
        ..Placement::default()
    };
    rides(scenario).into_iter().enumerate().map(place).collect()
}
