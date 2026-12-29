//! Finish the Incursion starter after the local Open kit has trimmed
//! sectors unreachable from the pad. Only the pathfinding pair changes.
//! The collision tree, MOPP and all Open scenario records stay pinned.
use map::Map;
use std::io::Cursor;
use tags::pathfinding::PathfindingData;

use crate::navigation::Ground;

type Cache<'a> = Map<Cursor<&'a [u8]>>;

fn error(e: impl std::fmt::Display) -> String {
    format!("Incursion navigation: {e}")
}

fn read(map: &mut Cache<'_>) -> Result<Ground, String> {
    let name = map
        .scenario()
        .and_then(|s| s.name.as_deref())
        .and_then(|s| s.rsplit(['/', '\\']).next());
    if name != Some("incursion") {
        return Err(error("expected the Incursion starter"));
    }
    crate::navigation::read(map)
}

/// Replace the Open kit's trimmed pathfinding with the checked pad and
/// flight tables. Reopen the result before handing it to the map cache.
pub fn pack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut map = Map::from_reader(Cursor::new(bytes)).map_err(error)?;
    let ground = read(&mut map)?;
    let old = PathfindingData::read(&mut map, ground.id)
        .map_err(error)?
        .ok_or("missing Open kit pathfinding")?;
    if old.checksum != ground.checksum || old.instance_refs.len() != ground.placements || !old.object_refs.is_empty() {
        return Err(error("unexpected Open kit tables"));
    }
    let mut pf = pathfind::incursion::tables(&ground.bsp, ground.checksum)?;
    // One for each placed object, naming none, as `pathfind::generate` has it.
    pf.instance_refs = vec![0xffff; ground.placements];
    if old == pf {
        return Ok(bytes.to_vec());
    }
    crate::navigation::pack(map, &ground, &pf)
}
