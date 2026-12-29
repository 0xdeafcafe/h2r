//! The two campaign levels that hold only a film: Arrival and Epilogue.
//! No script puts a player in them, so there is no [`Opening`] to read.
//! What they do name are places: starting locations when the scenario has
//! them, camera points and flags. The import puts the player on a floor at
//! one of these (`h3_convert::structure::floors`, docs/games/h3/campaign.md,
//! "The two film levels").
use super::{
    Error, FourCc, H3Map, Mission, Opening, PlayerStart, Result, Struct, ZoneMember, components,
    fields, playable_mission,
};
use std::io::{Read, Seek};

/// Stem and source map ID, in campaign order.
const LEVELS: [(&str, i64); 2] = [("005_intro", 3005), ("130_epilogue", 3130)];

/// Whether `stem` is a campaign level with a film and no player insertion.
pub fn cutscene_level(stem: &str) -> bool {
    LEVELS.iter().any(|(s, _)| *s == stem)
}

/// Whether `stem` is a campaign level the import converts: a mission with a
/// player insertion, or one of the two film levels.
pub fn campaign_map(stem: &str) -> bool {
    playable_mission(stem) || cutscene_level(stem)
}

/// What a [`Stand`] is in the source, in the order they are preferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StandKind {
    /// A player starting location.
    Start,
    /// A cutscene camera point. It can hang in the air.
    CameraPoint,
    /// A cutscene flag. It can hang in the air.
    Flag,
}

/// A place the source names, where a player might stand.
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub kind: StandKind,
    /// The camera point's or flag's name. Empty for a starting location.
    pub name: String,
    pub position: [f32; 3],
    /// Yaw and pitch in radians.
    pub facing: [f32; 2],
    /// The starting location's structure. Other stands do not name one.
    pub bsp_index: Option<usize>,
    /// The starting location's campaign player type, else zero.
    pub player_type: u16,
}

/// A film level's structures, and the places its scenario names.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutscene {
    /// The zone set the level loads.
    pub zone_index: usize,
    /// Its structures, in source order.
    pub members: Vec<ZoneMember>,
    /// Starting locations, then camera points, then flags, each in source order.
    pub stands: Vec<Stand>,
}

impl Cutscene {
    /// The opening before a floor is found: every start at the origin of the
    /// first structure. The import replaces the starts.
    pub fn unplaced(&self) -> Opening {
        let bsp_index = self.members.first().map_or(0, |m| m.bsp_index);
        self.opening(std::array::from_fn(|_| PlayerStart {
            player_type: 0,
            bsp_index,
            flag_index: PlayerStart::NO_FLAG,
            position: [0.0; 3],
            facing: [0.0; 2],
        }))
    }

    /// The opening these `starts` make. The scenario equips nobody, so both
    /// profiles are the first and no script sets a pitch.
    pub fn opening(&self, starts: [PlayerStart; 4]) -> Opening {
        Opening {
            zone_index: self.zone_index,
            members: self.members.clone(),
            starts,
            solo_profile: 0,
            coop_profile: 0,
            script_pitch: 0,
        }
    }
}

/// The zone to load out of `masks`, for a level whose film changes zones
/// itself: one that holds a starting location if any does, then the one
/// with the most structures, then one with structure zero, then the first.
/// A zone of one structure other than zero is passed over, since a single
/// structure must be the level's first.
fn choose_zone(masks: &[u32], starts: &[usize]) -> Option<usize> {
    let held = |mask: u32| starts.iter().any(|&bsp| bsp < 32 && mask & (1 << bsp) != 0);
    masks
        .iter()
        .enumerate()
        .filter(|&(_, &mask)| mask == 1 || mask.count_ones() > 1)
        .max_by_key(|&(i, &mask)| {
            (held(mask), mask.count_ones(), mask & 1, std::cmp::Reverse(i))
        })
        .map(|(i, _)| i)
}

// A place that is not a number is not a place. It is no reason to refuse
// the level, which has others or the floor itself.
fn pose<const N: usize>(row: &Struct, facing: &str) -> Option<([f32; 3], [f32; 2])> {
    let position = components::<3>(row, "position").ok()?;
    let angles = components::<N>(row, facing).ok()?;
    Some((position, [angles[0], angles[1]]))
}

/// Read a film level's zone and the places it names. The lack of starting
/// locations, squads or trigger volumes is not an error.
pub fn cutscene<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Cutscene> {
    let stem = map.header().name.as_str();
    let (_, id) = LEVELS
        .into_iter()
        .find(|(s, _)| *s == stem)
        .ok_or_else(|| Error::Unsupported(format!("{stem} is not a film level")))?;
    let s = fields(&mission.scenario.root);
    if map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id || s.int("map_id")? != id
    {
        return Err(Error::Invalid(format!(
            "{stem} does not match its source scenario"
        )));
    }
    let mut stands = Vec::new();
    for row in s.block("player_starting_locations")? {
        let Some((position, facing)) = pose::<2>(row, "facing") else { continue };
        stands.push(Stand {
            kind: StandKind::Start,
            name: String::new(),
            position,
            facing,
            bsp_index: usize::try_from(fields(row).int("bsp_index")?).ok(),
            player_type: fields(row).int("campaign_player_type")? as u16,
        });
    }
    for row in s.block("cutscene_camera_points")? {
        let Some((position, facing)) = pose::<3>(row, "orientation") else { continue };
        stands.push(Stand {
            kind: StandKind::CameraPoint,
            name: row.text("name").unwrap_or_default(),
            position,
            facing,
            bsp_index: None,
            player_type: 0,
        });
    }
    for row in s.block("cutscene_flags")? {
        let Some((position, facing)) = pose::<2>(row, "facing") else { continue };
        stands.push(Stand {
            kind: StandKind::Flag,
            name: map.string_id(fields(row).u32("name")?).unwrap_or_default().to_owned(),
            position,
            facing,
            bsp_index: None,
            player_type: 0,
        });
    }
    let masks: Vec<_> = mission.zones.iter().map(|z| z.mask).collect();
    let starts: Vec<_> = stands.iter().filter_map(|s| s.bsp_index).collect();
    let zone_index = choose_zone(&masks, &starts)
        .ok_or_else(|| Error::Invalid(format!("{stem} has no zone that loads on its own")))?;
    Ok(Cutscene {
        zone_index,
        members: mission.zone_members(zone_index)?,
        stands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{campaign, disc};

    #[test]
    fn film_levels_are_campaign_maps_without_a_player_insertion() {
        for stem in ["005_intro", "130_epilogue"] {
            assert!(cutscene_level(stem) && campaign_map(stem) && !playable_mission(stem));
        }
        assert!(campaign_map("010_jungle") && !cutscene_level("010_jungle"));
        for stem in ["guardian", "mainmenu", "unknown"] {
            assert!(!campaign_map(stem));
        }
    }

    #[test]
    fn the_zone_holds_a_start_then_the_most_structures() {
        assert_eq!(choose_zone(&[0b001, 0b011, 0b110, 0b011], &[]), Some(1));
        // A starting location decides, even for a smaller zone.
        assert_eq!(choose_zone(&[0b0111, 0b1010], &[3]), Some(1));
        // Structure zero, then the first zone, settle a tie.
        assert_eq!(choose_zone(&[0b110, 0b011], &[]), Some(1));
        assert_eq!(choose_zone(&[0b1], &[]), Some(0));
        // A single structure must be the first.
        assert_eq!(choose_zone(&[0b100, 0b001], &[2]), Some(1));
        assert_eq!(choose_zone(&[0b100], &[]), None);
        assert_eq!(choose_zone(&[], &[]), None);
    }

    #[test]
    #[ignore = "reads the Halo 3 campaign disc ($H3_ISO)"]
    fn disc_film_levels_name_places_to_stand() {
        let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 disc");
        let entries = campaign::inventory(image()).unwrap();
        for (stem, bsps) in [("005_intro", 3), ("130_epilogue", 4)] {
            let entry = entries.iter().find(|e| e.info.scenario == stem).unwrap();
            let mut set = disc::open_set(|| Ok(image()), stem).unwrap();
            let mission = campaign::read_mission(&mut set.main, entry).unwrap();
            assert_eq!(mission.bsps.len(), bsps, "{stem}");
            assert!(campaign::mission_opening(&set.main, &mission).is_err(), "{stem}");
            let scene = cutscene(&set.main, &mission).unwrap();
            let count = |kind| scene.stands.iter().filter(|s| s.kind == kind).count();
            println!(
                "{stem}: zone {} of {:?}, {} starts, {} camera points, {} flags",
                scene.zone_index,
                mission.zones.iter().map(|z| z.mask).collect::<Vec<_>>(),
                count(StandKind::Start),
                count(StandKind::CameraPoint),
                count(StandKind::Flag)
            );
            assert_eq!(scene.members, mission.zone_members(scene.zone_index).unwrap());
            assert!(!scene.stands.is_empty(), "{stem}");
        }
    }
}
