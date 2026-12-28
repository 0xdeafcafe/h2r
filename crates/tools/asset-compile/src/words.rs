//! Operations on the tag builder's relocatable records.
use map::TagId;
use map::build::{Block, FixupKind, TagSet};

use crate::Refusal;

pub(crate) fn u16_at(b: &Block, at: usize) -> u16 {
    b.bytes
        .get(at..at + 2)
        .and_then(|v| v.try_into().ok())
        .map_or(0, u16::from_le_bytes)
}

pub(crate) fn u32_at(b: &Block, at: usize) -> u32 {
    b.bytes
        .get(at..at + 4)
        .and_then(|v| v.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

pub(crate) fn float(b: &Block, at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}

pub(crate) fn point(b: &Block, at: usize) -> [f32; 3] {
    std::array::from_fn(|i| float(b, at + i * 4))
}

pub(crate) fn put_point(b: &mut Block, at: usize, p: [f32; 3]) {
    for (i, v) in p.into_iter().enumerate() {
        b.put_f32(at + i * 4, v);
    }
}

pub(crate) fn sid(b: &Block, at: u32, strings: &[String]) -> String {
    if let Some(value) = b.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::StringId(s) if f.offset == at => Some(s),
        _ => None,
    }) {
        return value.clone();
    }
    let raw = u32_at(b, at as usize);
    if raw == 0 || raw == u32::MAX {
        return String::new();
    }
    strings
        .get((raw & 0x00ff_ffff) as usize)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn datum(b: &Block, at: u32) -> Option<TagId> {
    let id = b
        .fixups
        .iter()
        .find_map(|f| match f.kind {
            FixupKind::TagId(id) if f.offset == at => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| TagId(u32_at(b, at as usize)));
    (id != TagId::NULL && id.0 != 0).then_some(id)
}

pub(crate) fn clear(b: &mut Block, at: u32, width: usize) {
    b.fixups
        .retain(|f| f.offset < at || f.offset >= at + width as u32);
    b.bytes[at as usize..at as usize + width].fill(0);
}

pub(crate) fn set_sid(b: &mut Block, at: u32, s: &str) {
    clear(b, at, 4);
    if !s.is_empty() {
        b.string_id(at, s);
    }
}

pub(crate) fn set_ref(b: &mut Block, at: u32, id: Option<TagId>) {
    clear(b, at, 8);
    if let Some(id) = id {
        b.tag_ref(at, id);
    } else {
        b.put_u32(at as usize, u32::MAX)
            .put_u32(at as usize + 4, u32::MAX);
    }
}

pub(crate) fn rows(b: &Block, at: u32, stride: usize) -> Result<Vec<Block>, Refusal> {
    let fail = || {
        Refusal::new(
            "tag data",
            format!("the block at {at:#x} has no readable {stride}-byte records"),
            "Choose a donor with complete tags, or rebuild the model",
        )
    };
    let Some(f) = b.fixups.iter().find(|f| f.offset == at) else {
        return if u32_at(b, at as usize) == 0 {
            Ok(Vec::new())
        } else {
            Err(fail())
        };
    };
    let FixupKind::Block { count, child } = &f.kind else {
        return Err(fail());
    };
    let len = (*count as usize).checked_mul(stride).ok_or_else(fail)?;
    let bytes = child.bytes.get(..len).ok_or_else(fail)?;
    let mut out: Vec<Block> = bytes
        .chunks_exact(stride)
        .map(|row| Block::new(row.to_vec()))
        .collect();
    for f in &child.fixups {
        let n = f.offset as usize / stride;
        let row = out.get_mut(n).ok_or_else(fail)?;
        row.fixup(f.offset % stride as u32, f.kind.clone());
    }
    Ok(out)
}

pub(crate) fn set_rows(b: &mut Block, at: u32, stride: usize, align: u32, rows: Vec<Block>) {
    clear(b, at, 8);
    if rows.is_empty() {
        return;
    }
    let n = rows.len();
    let mut child = Block::zeroed(n * stride).aligned(align);
    for (i, row) in rows.into_iter().enumerate() {
        let offset = i * stride;
        child.bytes[offset..offset + stride].copy_from_slice(&row.bytes);
        for f in row.fixups {
            child.fixup(offset as u32 + f.offset, f.kind);
        }
    }
    b.block(at, n as u32, child);
}

pub(crate) fn address(set: &TagSet, id: TagId) -> Option<String> {
    let tag = set.tag(id)?;
    let path = set.slots.get(id.index())?.name.as_deref()?;
    Some(format!("{}:{path}", tag.group))
}
