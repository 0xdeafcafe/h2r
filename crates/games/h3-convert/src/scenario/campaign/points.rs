//! Compact command points follow the insertion set. Each set owns one
//! collision slot, even when the source BSP belongs to several zones.
use super::{Block, Result, SCRIPTING_DATA, invalid, name32};
use crate::scenario::{FixupKind, put_block, put3};
use h3_map::campaign::squads::CommandPoint;
fn set(name: &str, slot: u16, points: Vec<Block>) -> Result<Block> {
    let mut s = Block::zeroed(0x30);
    name32(&mut s, 0, name)?;
    s.put_u16(0x28, slot).put_u16(0x2a, u16::MAX);
    put_block(&mut s, 0x20, 0x3c, points);
    Ok(s)
}

fn row(p: &CommandPoint) -> Result<Block> {
    let mut b = Block::zeroed(0x3c);
    name32(&mut b, 0, &p.name)?;
    put3(&mut b, 0x20, p.position);
    b.put_u16(0x2c, u16::MAX)
        .put_u32(0x30, u32::MAX)
        .put_f32(0x34, p.facing[0])
        .put_f32(0x38, p.facing[1]);
    Ok(b)
}

pub(super) fn append<const N: usize>(
    root: &mut Block,
    groups: [(&str, u16, Vec<&CommandPoint>); N],
) -> Result<()> {
    let bad = || invalid("unexpected campaign insertion point sets");
    let Some(FixupKind::Block {
        count: 1,
        child: data,
    }) = root
        .fixups
        .iter_mut()
        .find(|f| f.offset == SCRIPTING_DATA)
        .map(|f| &mut f.kind)
    else {
        return Err(bad());
    };
    let Some(FixupKind::Block {
        count,
        child: starts,
    }) = data
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0)
        .map(|f| &mut f.kind)
    else {
        return Err(bad());
    };
    if *count != 1 || starts.bytes.len() != 0x30 {
        return Err(bad());
    }

    let mut sets = vec![starts.clone()];
    for (name, slot, points) in groups {
        if points.is_empty() || slot >= 16 {
            return Err(bad());
        }
        sets.push(set(
            name,
            slot,
            points.into_iter().map(row).collect::<Result<_>>()?,
        )?);
    }
    *starts = crate::scenario::array(sets, 0x30);
    *count = 1 + N as u32;
    Ok(())
}
