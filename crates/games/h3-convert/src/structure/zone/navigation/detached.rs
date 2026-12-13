//! Standalone XY projection in the source navigation block at +0x70.
//! Its polygons have no surface, object or adjacent terrain sector. Keep
//! them in their original graph, never attach them to an arbitrary floor.
use super::*;
use std::collections::BTreeSet;

const WALKABLE_FLOOR: i64 = (1 << 0) | (1 << 4);
const THRESHOLD: u16 = 1 << 5;
pub(super) const UNBOUND: &str = "navigation auxiliary 2D roots without an H2 binding";

fn read_ref(row: &Struct) -> Result<Ref> {
    Ok(Ref(int(row, "node_ref_or_sector_ref")? as u32))
}

pub(super) fn read(nav: &Struct) -> Result<Option<Ref>> {
    let roots = block(nav, "auxiliary_bsp2d_refs")?;
    if roots.is_empty() {
        return Ok(None);
    }
    let [row] = roots else {
        return Err(invalid("ambiguous auxiliary navigation roots"));
    };
    let root = read_ref(row)?;
    if !matches!(root.target(), RefTarget::Node(_)) {
        return Err(invalid("invalid auxiliary navigation root"));
    }

    let nodes = block(nav, "bsp2d_nodes")?;
    let sectors = block(nav, "sectors")?;
    let vertices = block(nav, "vertices")?;
    let mut seen = BTreeSet::new();
    let mut work = vec![root];
    let mut floors = 0;
    while let Some(r) = work.pop() {
        if r == Ref::NONE || !seen.insert(r.0) {
            continue;
        }
        match r.target() {
            RefTarget::None => continue,
            RefTarget::Node(i) => {
                let node = nodes
                    .get(i as usize)
                    .ok_or_else(|| invalid("auxiliary node index"))?;
                for field in ["left_child", "right_child"] {
                    let child = Ref(int(node, field)? as u32);
                    if matches!(child.target(), RefTarget::Node(j) if j >= i) {
                        return Err(invalid("auxiliary navigation child order"));
                    }
                    work.push(child);
                }
            }
            RefTarget::Sector(i) => {
                let s = sectors
                    .get(i as usize)
                    .ok_or_else(|| invalid("auxiliary sector index"))?;
                if int(s, "path_finding_sector_flags")? != WALKABLE_FLOOR
                    || int(s, "hint_index")? as u16 != NONE
                {
                    return Err(invalid("unsupported auxiliary navigation sector"));
                }
                floors += 1;
            }
        }
    }
    if floors == 0 {
        return Err(invalid("empty auxiliary navigation tree"));
    }

    // Reject *any* incoming reference, including one into a subtree.
    let outside = |r: Ref| {
        if seen.contains(&r.0) {
            Err(invalid("shared auxiliary navigation tree"))
        } else {
            Ok(())
        }
    };
    for (i, n) in nodes.iter().enumerate() {
        if !seen.contains(&Ref::node(i as u32).0) {
            outside(Ref(int(n, "left_child")? as u32))?;
            outside(Ref(int(n, "right_child")? as u32))?;
        }
    }
    let check_surface_refs = |owner: &Struct| -> Result<()> {
        for r in block(owner, "bsp2d_refs")? {
            outside(read_ref(r)?)?;
        }
        Ok(())
    };
    check_surface_refs(nav)?;
    for object in block(nav, "object_refs")? {
        for bsp in block(object, "bsps")? {
            check_surface_refs(bsp)?;
        }
    }
    let links = block(nav, "links")?;
    let mut owned = BTreeSet::new();
    let local = |i: u16| seen.contains(&u32::from(i));
    for (i, link) in links.iter().enumerate() {
        let a = int(link, "left_sector")? as u16;
        let b = int(link, "right_sector")? as u16;
        if !local(a) && !local(b) {
            continue;
        }
        owned.insert(i);
        if [a, b].into_iter().any(|i| i != NONE && !local(i))
            || int(link, "link_flags")? as u16 & !THRESHOLD != 0
            || int(link, "hint_index")? as u16 != NONE
        {
            return Err(invalid("auxiliary navigation crosses another graph"));
        }
        for name in ["vertex_1", "vertex_2"] {
            let v = vertices
                .get(int(link, name)? as u16 as usize)
                .ok_or_else(|| invalid("auxiliary navigation vertex"))?;
            if floats::<3>(v, "point")?[2] != 0.0 {
                return Err(invalid("auxiliary navigation is not an XY projection"));
            }
        }
    }
    // Ring successors and first links are independent indices. A link
    // may target this graph even when both sector fields look private.
    for (i, sector) in sectors.iter().enumerate() {
        let first = int(sector, "first_link")? as usize;
        if seen.contains(&(i as u32)) != owned.contains(&first) {
            return Err(invalid("shared auxiliary navigation first link"));
        }
    }
    for (i, link) in links.iter().enumerate() {
        for field in ["forward_link", "reverse_link"] {
            let j = int(link, field)? as u16;
            if j != NONE && owned.contains(&i) != owned.contains(&usize::from(j)) {
                return Err(invalid("shared auxiliary navigation successor"));
            }
        }
    }
    for hint in block(nav, "pathfinding_hints")? {
        match int(hint, "hint_type")? {
            0 if owned.contains(&(int(hint, "hint_data_0")? as usize)) => {
                return Err(invalid("intersection targets auxiliary navigation"));
            }
            1 | 6 => outside(Ref::sector((int(hint, "hint_data_2")? as u32) >> 16))?,
            5 => outside(Ref::sector(int(hint, "hint_data_0")? as u16 as u32))?,
            _ => {}
        }
    }

    Ok(Some(root))
}
