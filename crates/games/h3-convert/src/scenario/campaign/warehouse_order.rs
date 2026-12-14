//! A physical order for the area set common to both Room A branches.
//! Its firing positions belong to the joined Workertown/Warehouse slot.
use super::*;
use crate::scenario::{floats, int, put_block, put3};
use crate::structure::zone::Member;

pub(super) const NAME: &str = "obj_wh_flood";
const ZONES: u32 = 0x168;
const ORDERS: u32 = 0x240;

pub(super) fn install(
    root: &mut Block,
    mission: &Mission,
    members: &[Member],
    selected: BTreeSet<usize>,
) -> Result<()> {
    let bad = || invalid("unresolved Warehouse firing position or area");
    if [ZONES, ORDERS].into_iter().any(|at| {
        root.fixups.iter().any(|f| f.offset == at)
            || root.bytes.get(at as usize..at as usize + 8) != Some(&[0; 8][..])
    }) {
        return Err(invalid("Warehouse AI zone or order already occupied"));
    }
    let zone = mission
        .scenario
        .root
        .block("zones")
        .and_then(|zones| zones.get(2))
        .ok_or_else(bad)?;
    if zone.text("name").as_deref() != Some("zn_warehouse")
        || int(zone, "flags")? != 1
        || int(zone, "manual_bsp_index")? != 1
        || selected.is_empty()
    {
        return Err(bad());
    }
    let member = members
        .iter()
        .find(|m| m.source.bsp_index == 1)
        .ok_or_else(bad)?;
    let sectors = member
        .sectors
        .as_ref()
        .ok_or_else(|| invalid("missing complete Warehouse navigation"))?;
    let areas = zone.block("areas").ok_or_else(bad)?;
    let points = zone.block("firing_positions").ok_or_else(bad)?;
    let mut out = Block::zeroed(0x38);
    name32(&mut out, 0, "zn_warehouse")?;
    out.put_u32(0x20, 1).put_u16(0x24, 1);
    let mut positions = Vec::new();
    let mut rows = Vec::new();
    let mut primary = Vec::new();
    for src in selected {
        let a = areas.get(src).ok_or_else(bad)?;
        let first = usize::try_from(int(a, "firing_position_start_index")?).map_err(|_| bad())?;
        let count = usize::try_from(int(a, "firing_position_count")?).map_err(|_| bad())?;
        let deviation = a.float("standard_deviation").ok_or_else(bad)?;
        let mean = floats(a, "relative_mean_point")?;
        if count == 0
            || positions.len() + count > i16::MAX as usize
            || int(a, "area_flags")? != 0
            || int(a, "reference_frame_index")? != -1
            || int(a, "manual_reference_frame_index")? != -1
            || int(a, "bsp_index")? != -1
            || !a.block("flight_hints").is_some_and(|h| h.is_empty())
            || !mean.iter().all(|n| n.is_finite())
            || !deviation.is_finite()
            || deviation < 0.
        {
            return Err(bad());
        }
        let id = rows.len() as u16;
        let mut area = Block::zeroed(0x88);
        name32(&mut area, 0, &a.text("name").ok_or_else(bad)?)?;
        put3(&mut area, 0x24, mean);
        area.put_u16(0x30, u16::MAX)
            .put_f32(0x34, deviation)
            .put_u16(0x38, positions.len() as u16)
            .put_u16(0x3a, count as u16)
            .put_u16(0x7c, u16::MAX);
        let mut occupancy = [0u32; 16];
        for point in points.get(first..first + count).ok_or_else(bad)? {
            let cluster = member
                .clusters
                .clone()
                .nth(int(point, "cluster_index")? as usize)
                .ok_or_else(bad)?;
            let sector = sectors
                .clone()
                .nth(int(point, "sector_index")? as usize)
                .ok_or_else(bad)?;
            let pos = floats(point, "position")?;
            let [yaw, pitch] = floats(point, "normal")?;
            let flags = int(point, "flags")?;
            if int(point, "area_index")? != src as i64
                || int(point, "bsp_index")? != 1
                || int(point, "bsp_index_18")? != 1
                || int(point, "reference_frame_index")? != -1
                || int(point, "posture_flags")? != 0
                || !matches!(flags, 0x41 | 0x42 | 0x44 | 0x54)
                || !pos.iter().all(|n| n.is_finite())
                || !yaw.is_finite()
                || !pitch.is_finite()
                || sector >= u16::MAX as usize
                || cluster >= 512
            {
                return Err(bad());
            }
            occupancy[cluster / 32] |= 1 << (cluster % 32);
            let mut p = Block::zeroed(0x20);
            put3(&mut p, 0, pos);
            p.put_u16(0xc, u16::MAX)
                .put_u16(0xe, flags as u16)
                .put_u16(0x10, id)
                .put_u16(0x12, cluster as u16)
                .put_u32(0x14, sector as u32)
                .put_f32(0x18, yaw)
                .put_f32(0x1c, pitch);
            positions.push(p);
        }
        for (word, bits) in occupancy.into_iter().enumerate() {
            area.put_u32(0x3c + word * 4, bits);
        }
        rows.push(area);
        let mut target = Block::zeroed(8);
        target.put_u16(6, id); // normal area, zone zero
        primary.push(target);
    }
    put_block(&mut out, 0x28, 0x20, positions);
    put_block(&mut out, 0x30, 0x88, rows);
    let mut order = Block::zeroed(0x7c);
    name32(&mut order, 0, NAME)?;
    // Let the actor choose its combat style. No entry script or follow squad.
    order
        .put_u16(0x20, u16::MAX)
        .put_u16(0x4c, u16::MAX)
        .put_u16(0x4e, u16::MAX);
    put_block(&mut order, 0x54, 8, primary);
    put_block(root, ZONES, 0x38, vec![out]);
    put_block(root, ORDERS, 0x7c, vec![order]);
    Ok(())
}
