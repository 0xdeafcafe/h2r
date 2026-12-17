//! Build connected native AI ground for a campaign starter's single structure.
//! The existing Incursion starter also uses the pinned BSP writer below.
use map::{CacheType, FourCC, Map, TagId, build::TagSet};
use scenario_edit::{MapSource, Session, nav_view::LevelPathfinding};
use std::io::Cursor;
use tags::{
    collision::Bsp,
    geometry::TagView,
    pathfinding::{PathfindingData, SBSP_COLLISION_FIELD, SBSP_PATHFINDING_FIELD},
};

type Cache<'a> = Map<Cursor<&'a [u8]>>;

fn error(e: impl std::fmt::Display) -> String {
    format!("structure navigation: {e}")
}

pub(crate) fn read(map: &mut Cache<'_>) -> Result<(TagId, Bsp, u32), String> {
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
        return Err(error("expected a structure without instanced geometry"));
    }
    let offset = row.as_ptr() as usize - payload.as_ptr() as usize;
    let collision = Bsp::decode_structure(&payload, loc.address, offset).map_err(error)?;
    Ok((
        id,
        collision,
        u32::from_le_bytes(root[8..12].try_into().unwrap()),
    ))
}

/// Append the tables without moving collision, MOPP or the other structure blocks.
pub(crate) fn pack(
    mut map: Cache<'_>,
    id: TagId,
    bsp: &Bsp,
    checksum: u32,
    pf: &PathfindingData,
) -> Result<Vec<u8>, String> {
    let element = pathfind::build::element(pf).map_err(error)?;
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
        || &saved_bsp != bsp
        || saved_checksum != checksum
        || PathfindingData::read(&mut saved, id)
            .map_err(error)?
            .as_ref()
            != Some(pf)
    {
        return Err(error("packed structure or pathfinding failed readback"));
    }
    Ok(out)
}

/// Only retain surfaces reachable from the chosen floor, preserving the
/// surface-indexed refs (including NONE for disconnected ledges).
pub(crate) fn connected(
    id: TagId,
    pf: &PathfindingData,
    anchor: [f32; 3],
) -> Result<PathfindingData, String> {
    let mut level = LevelPathfinding::default();
    level.add(0, id, Some(pf));
    if level.sectors.len() != pf.sectors.len() {
        return Err(error("broken sector ring"));
    }
    let start = level
        .locate(anchor, Some(0))
        .filter(|on| on.floor)
        .ok_or_else(|| error("anchor is not on a walkable surface"))?;
    let islands = level.islands();
    let keep: Vec<_> = islands
        .iter()
        .map(|&island| island == islands[start.index])
        .collect();
    pathfind::trim::keep_sectors(pf, &keep)
        .map(|(data, _)| data)
        .map_err(error)
}

#[derive(serde::Serialize)]
pub struct Report {
    pub surfaces: usize,
    pub generated: usize,
    pub sectors: usize,
    pub links: usize,
    pub bound: usize,
    pub kept: usize,
}

/// Create a separate session so neither a failed bind nor a successful
/// export changes the source map or its undo history.
pub fn build(source: &Session, anchor: [f32; 3]) -> Result<(Session, Report), String> {
    let name = source.map_name().ok_or("no map is open")?;
    let bytes = scenario_edit::package::edited_bytes(
        source.source().ok_or("no map source")?,
        source.scenario().ok_or("no scenario")?,
    )
    .map_err(error)?;
    let mut map = Map::from_reader(Cursor::new(bytes.as_slice())).map_err(error)?;
    if map.header().cache_type != CacheType::Campaign {
        return Err(error("expected a campaign map"));
    }
    let (id, bsp, checksum) = read(&mut map)?;
    if scenario_edit::geometry::scenario_bsps(&mut map).map_err(error)? != [id] {
        return Err(error("the scenario must reference its single structure"));
    }
    if PathfindingData::read(&mut map, id)
        .map_err(error)?
        .is_some()
    {
        return Err(error("the structure already has pathfinding"));
    }
    let all =
        pathfind::generate::generate(&bsp, 0, checksum, &Default::default()).map_err(error)?;
    let pf = connected(id, &all, anchor)?;
    let surfaces = bsp.surfaces.len();
    if let Some(reason) = pf.validate(Some(surfaces)).first() {
        return Err(error(reason));
    }
    let packed = pack(map, id, &bsp, checksum, &pf)?;
    drop(bytes);
    let mut src = MapSource::file(format!("{name}.map"));
    src.bytes = Some(packed.into());
    let mut copy = Session::new();
    copy.build_scenes = false;
    copy.open_derived(src, name, None, "").map_err(error)?;
    let bind = copy.bind_firing_positions(None, None).map_err(error)?;
    if !bind.missed.is_empty() {
        return Err(error(format!(
            "firing positions outside the connected ground (zone, position): {:?}",
            bind.missed
        )));
    }
    if let Some(f) = copy
        .audit_encounters()
        .into_iter()
        .find(|f| f.severity == scenario_edit::encounters::Severity::Error)
    {
        return Err(error(f.message));
    }
    let report = Report {
        surfaces,
        generated: all.sectors.len(),
        sectors: pf.sectors.len(),
        links: pf.links.len(),
        bound: bind.bound,
        kept: bind.kept,
    };
    Ok((copy, report))
}
