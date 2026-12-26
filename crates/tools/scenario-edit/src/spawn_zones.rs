//! The scenario's spawn zones, read only
//! (docs/apps/studio/view-gameplay-objects.md, "Spawn influence"): the
//! weighted cylinders Halo 2 adds to a spawn's score, from the scenario's
//! spawn data (root `+0x318`). The game reads them at `0x0023b170` and scores
//! them at `0x0023b060`: a zone's whole weight inside its inner radius,
//! falling evenly to nothing at its outer one.
use game_markers::{Area, SpawnUse, area};
use tags::bytes::{f32_at, u32_at};

use crate::geometry::Vec3;
use crate::{Error, Result};

/// The spawn data block's count and pointer in the scenario root, and its
/// element's size.
const SPAWN_DATA: (usize, usize) = (0x318, 0x60);
/// The respawn zones and the initial spawn zones in that element.
const LISTS: [(SpawnUse, usize); 2] = [(SpawnUse::Respawn, 0x50), (SpawnUse::Start, 0x58)];
/// A zone's size.
const ZONE: usize = 0x30;
/// Past this many zones a count is not a count. The game itself keeps the
/// first 0x80 (`0x0023b336`).
const MAX_ZONES: u32 = 1024;

/// One spawn zone.
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnZone {
    pub spawn: SpawnUse,
    /// Its row in its own list.
    pub row: usize,
    pub name_id: u32,
    pub name: Option<String>,
    /// The teams it counts for, a bit a team; 0 for none named.
    pub teams: u32,
    /// The game types it counts in, a bit a type.
    pub games: u32,
    pub position: Vec3,
    /// How far it reaches under and over its position (`0x0023b3f0`): its own
    /// heights, else the spawn data's shared ones, either way signed.
    pub below: f32,
    pub above: f32,
    /// Neither the zone nor the spawn data gives one of the heights, so the
    /// game takes the multiplayer globals' (`+0x154` lower, `+0x150` upper of
    /// the constants). Here that height is a marker zone's default.
    pub globals_height: bool,
    pub inner: f32,
    pub outer: f32,
    pub weight: f32,
}

impl SpawnZone {
    /// The name the agent API and the outliner use: `respawn_zones[2]`.
    pub fn id(&self) -> String {
        let list = match self.spawn {
            SpawnUse::Respawn => "respawn_zones",
            SpawnUse::Start => "initial_spawn_zones",
        };
        format!("{list}[{}]", self.row)
    }

    /// Its one team, or `None` for a zone of no team or several.
    pub fn team(&self) -> Option<u8> {
        let teams = self.teams & 0xff;
        (teams.count_ones() == 1).then(|| teams.trailing_zeros() as u8)
    }

    /// Its outer cylinder; `None` for one that covers no ground.
    pub fn area(&self) -> Option<Area> {
        let sound = self.position.iter().all(|c| c.is_finite()) && self.outer.is_finite();
        (sound && self.outer > 0.0).then(|| Area {
            below: self.below,
            above: self.above,
            ..Area::radius(self.outer)
        })
    }
}

/// Every spawn zone of a scenario, respawn zones first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpawnZones {
    pub zones: Vec<SpawnZone>,
    /// Why they did not read, when they did not. The map still opens.
    pub error: Option<String>,
}

impl SpawnZones {
    /// The zones of the scenario payload `root`; `read(address, size)` gives
    /// a block's bytes.
    pub(crate) fn decode(root: &[u8], read: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>) -> Self {
        match Self::try_decode(root, read) {
            Ok(zones) => Self { zones, error: None },
            Err(e) => Self { zones: Vec::new(), error: Some(e.to_string()) },
        }
    }

    fn try_decode(
        root: &[u8],
        read: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>,
    ) -> Result<Vec<SpawnZone>> {
        let (at, size) = SPAWN_DATA;
        let (count, pointer) = (u32_at(root, at), u32_at(root, at + 4));
        if count == 0 {
            return Ok(Vec::new());
        }
        // A scenario has one spawn data element, and the game reads the first.
        let data = read(pointer, size as u32)?;
        // The lower one is shared at `+0x0` and the upper at `+0x4`
        // (`0x0023b43b`, `0x0023b49a`).
        let height = |own: f32, shared: f32| {
            [own, shared].into_iter().map(f32::abs).find(|h| h.is_finite() && *h > 0.0)
        };
        let shared = [f32_at(&data, 0), f32_at(&data, 4)];
        let mut out = Vec::new();
        for (spawn, at) in LISTS {
            let (count, pointer) = (u32_at(&data, at), u32_at(&data, at + 4));
            if count == 0 {
                continue;
            }
            if count > MAX_ZONES {
                return Err(Error::Invalid("a spawn zone list is not valid"));
            }
            let rows = read(pointer, count * ZONE as u32)?;
            out.extend(rows.chunks_exact(ZONE).enumerate().map(|(row, b)| {
                let (inner, outer) = (f32_at(b, 0x24), f32_at(b, 0x28));
                let below = height(f32_at(b, 0x1c), shared[0]);
                let above = height(f32_at(b, 0x20), shared[1]);
                SpawnZone {
                    spawn,
                    row,
                    name_id: u32_at(b, 0),
                    name: None,
                    teams: u32_at(b, 4),
                    games: u32_at(b, 8),
                    position: [0x10, 0x14, 0x18].map(|at| f32_at(b, at)),
                    below: below.unwrap_or(area::DEFAULT_BELOW),
                    above: above.unwrap_or(area::DEFAULT_ABOVE),
                    globals_height: below.is_none() || above.is_none(),
                    inner: if inner.is_finite() { inner.clamp(0.0, outer.max(0.0)) } else { 0.0 },
                    outer,
                    weight: f32_at(b, 0x2c),
                }
            }));
        }
        Ok(out)
    }

    /// Name each zone from the map's string-ID table (index in the low 24
    /// bits).
    pub(crate) fn resolve_names(&mut self, strings: &[Option<String>]) {
        for z in &mut self.zones {
            z.name = strings
                .get((z.name_id & 0x00ff_ffff) as usize)
                .cloned()
                .flatten()
                .filter(|s| !s.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scenario, fixture};
    use std::io::Cursor;

    fn open(bytes: Vec<u8>) -> Scenario {
        Scenario::read(&mut map::Map::from_reader(Cursor::new(bytes)).unwrap()).unwrap()
    }

    #[test]
    fn a_scenario_gives_its_respawn_and_initial_zones() {
        let zones = open(fixture::fixture_with_spawn_zones()).spawn_zones().clone();
        assert_eq!(zones.error, None);
        let ids: Vec<_> = zones.zones.iter().map(SpawnZone::id).collect();
        assert_eq!(ids, ["respawn_zones[0]", "respawn_zones[1]", "initial_spawn_zones[0]"]);
        let first = &zones.zones[0];
        assert_eq!(first.position, [102.0, 101.0, 0.5]);
        assert_eq!((first.inner, first.outer, first.weight), (2.0, 5.0, 10.0));
        // Its own heights, whichever way the lower one is written.
        assert_eq!((first.below, first.above), (1.0, 3.0));
        assert_eq!(first.team(), Some(1));
        let area = first.area().unwrap();
        assert_eq!((area.shape.clone(), area.below, area.above), (game_markers::Shape::Radius(5.0), 1.0, 3.0));
        // Two teams are no one team's, and no height of its own is the
        // spawn data's.
        assert_eq!(zones.zones[1].team(), None);
        assert_eq!((zones.zones[1].below, zones.zones[1].above), (0.25, 0.75));
        assert_eq!(zones.zones[2].spawn, SpawnUse::Start);
    }

    #[test]
    fn a_scenario_without_spawn_data_has_no_zones() {
        assert_eq!(*open(fixture::fixture()).spawn_zones(), SpawnZones::default());
    }

    /// A list that does not read says why, and the map still opens.
    #[test]
    fn broken_zones_leave_the_map_open() {
        let mut b = fixture::fixture_with_spawn_zones();
        fixture::put(&mut b, fixture::sfile(fixture::SPAWN_DATA_AT) + 0x50, 5000);
        let scenario = open(b);
        assert!(scenario.spawn_zones().zones.is_empty());
        assert!(scenario.spawn_zones().error.is_some());
    }

    /// With no height in the zone or the spawn data the game asks the
    /// multiplayer globals, which the scenario does not hold.
    #[test]
    fn a_zone_with_no_height_says_it_is_the_globals() {
        let mut b = fixture::fixture_with_spawn_zones();
        assert!(open(b.clone()).spawn_zones().zones.iter().all(|z| !z.globals_height));
        fixture::putf(&mut b, fixture::sfile(fixture::SPAWN_DATA_AT) + 4, 0.0);
        let zones = open(b).spawn_zones().zones.clone();
        assert_eq!(zones.iter().map(|z| z.globals_height).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!((zones[1].below, zones[1].above), (0.25, area::DEFAULT_ABOVE));
    }

    #[test]
    fn a_zone_that_covers_no_ground_has_no_area() {
        let mut z = open(fixture::fixture_with_spawn_zones()).spawn_zones().zones[0].clone();
        z.outer = 0.0;
        assert_eq!(z.area(), None);
        z.outer = f32::NAN;
        assert_eq!(z.area(), None);
    }
}
