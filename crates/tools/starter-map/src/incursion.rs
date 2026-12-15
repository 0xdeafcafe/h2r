//! Finish the Incursion starter after the local Open kit has trimmed
//! sectors unreachable from the pad. Only the pathfinding pair changes.
//! The collision tree, MOPP and all Open scenario records stay pinned.
use map::{FourCC, Map, TagId, build::TagSet};
use std::io::Cursor;
use tags::{
    collision::Bsp,
    geometry::TagView,
    pathfinding::{PathfindingData, SBSP_COLLISION_FIELD, SBSP_PATHFINDING_FIELD},
};

type Cache<'a> = Map<Cursor<&'a [u8]>>;

fn error(e: impl std::fmt::Display) -> String {
    format!("Incursion navigation: {e}")
}

fn read(map: &mut Cache<'_>) -> Result<(TagId, Bsp, u32), String> {
    let name = map
        .scenario()
        .and_then(|s| s.name.as_deref())
        .and_then(|s| s.rsplit(['/', '\\']).next());
    if name != Some("incursion") {
        return Err(error("expected the Incursion starter"));
    }
    let mut structures = map.tags().iter().filter(|t| t.group == FourCC(*b"sbsp"));
    let tag = structures.next().ok_or("missing structure")?;
    if structures.next().is_some() {
        return Err(error("expected one structure"));
    }
    let id = tag.id;
    let loc = tag.location.ok_or("structure has no payload")?;
    let payload = map.read_tag_bytes(id).map_err(error)?;
    let view = TagView::new(&payload, loc.address);
    let root = view.at(0, 0x148).map_err(error)?;
    let records = view
        .block(root, SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE)
        .map_err(error)?;
    let [row] = records.as_slice() else {
        return Err(error("expected one collision BSP"));
    };
    if root[0x140..0x144] != [0; 4] {
        return Err(error("unexpected static instances on the pad"));
    }
    let offset = row.as_ptr() as usize - payload.as_ptr() as usize;
    let collision = Bsp::decode_structure(&payload, loc.address, offset).map_err(error)?;
    Ok((
        id,
        collision,
        u32::from_le_bytes(root[8..12].try_into().unwrap()),
    ))
}

/// Replace the Open kit's trimmed pathfinding with the checked pad and
/// flight tables. Reopen the result before handing it to the map cache.
pub fn pack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut map = Map::from_reader(Cursor::new(bytes)).map_err(error)?;
    let (id, bsp, checksum) = read(&mut map)?;
    let old = PathfindingData::read(&mut map, id)
        .map_err(error)?
        .ok_or("missing Open kit pathfinding")?;
    if old.checksum != checksum || !old.instance_refs.is_empty() || !old.object_refs.is_empty() {
        return Err(error("unexpected Open kit tables"));
    }
    let pf = pathfind::incursion::tables(&bsp, checksum)?;
    if old == pf {
        return Ok(bytes.to_vec());
    }
    let element = pathfind::build::element(&pf).map_err(error)?;
    let loc = map
        .tag(id)
        .map_err(error)?
        .location
        .ok_or("missing BSP location")?;
    let at = loc
        .file_offset()
        .map_err(error)?
        .checked_sub(0x800)
        .ok_or("BSP in map header")?;
    let at = usize::try_from(at).map_err(error)? + SBSP_PATHFINDING_FIELD;
    let mut set = TagSet::from_map(&mut map).map_err(error)?;
    let allocated = set.append_pinned_blocks(&[element]).map_err(error)?;
    let [(address, _)] = allocated.as_slice() else {
        return Err(error("missing pathfinding allocation"));
    };
    let prefix = &mut set.pinned.as_mut().ok_or("missing pinned map")?.file;
    let pair = prefix
        .get_mut(at..at + 8)
        .ok_or("structure outside pinned prefix")?;
    pair[..4].copy_from_slice(&1u32.to_le_bytes());
    pair[4..].copy_from_slice(&address.to_le_bytes());
    let (out, _) = set.build().map_err(error)?;
    let mut saved = Map::from_reader(Cursor::new(out.as_slice())).map_err(error)?;
    let (saved_id, saved_bsp, saved_checksum) = read(&mut saved)?;
    if saved_id != id
        || saved_bsp != bsp
        || saved_checksum != checksum
        || PathfindingData::read(&mut saved, id)
            .map_err(error)?
            .as_ref()
            != Some(&pf)
    {
        return Err(error("packed structure or pathfinding failed readback"));
    }
    Ok(out)
}
