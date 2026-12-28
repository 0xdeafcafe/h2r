use std::collections::HashMap;

use map::build::{Block, FixupKind, Slot, TagPayload, TagSet};
use map::{FourCC, TagId};

/// Initial map slots are pinned. A new tag takes a number after every tag
/// the editor still knows about, even if an Undo has removed its placement.
pub(super) fn reuse(
    set: &mut TagSet,
    first: usize,
    previous: &[(FourCC, String, TagId)],
    reserved: usize,
) -> Result<HashMap<TagId, TagId>, String> {
    if previous.is_empty() && reserved <= first {
        return Ok(HashMap::new());
    }
    let key = |group, path: &str| (group, path.to_ascii_lowercase());
    let prior: HashMap<_, _> = previous
        .iter()
        .map(|(group, path, id)| (key(*group, path), *id))
        .collect();
    let end = previous
        .iter()
        .map(|(_, _, id)| id.index() + 1)
        .max()
        .unwrap_or(first);
    let mut next = first.max(reserved).max(end);
    let mut moves = Vec::new();
    let mut ids = HashMap::new();
    for mut slot in set.slots.drain(first..) {
        let Some((tag, path)) = slot.tag.as_mut().zip(slot.name.as_deref()) else {
            continue;
        };
        let id = if let Some(&id) = prior.get(&key(tag.group, path)) {
            if id.index() < first {
                return Err(format!(
                    "{path} would use a tag number in the original level"
                ));
            }
            id
        } else {
            let index = u16::try_from(next)
                .ok()
                .filter(|n| *n < u16::MAX)
                .ok_or("The level has no free tag numbers")?;
            next += 1;
            TagId(u32::from(set.salt_base.wrapping_add(index)) << 16 | u32::from(index))
        };
        ids.insert(tag.id, id);
        tag.id = id;
        moves.push((id.index(), slot));
    }
    set.slots.resize_with(next, || Slot {
        name: None,
        tag: None,
    });
    for (index, slot) in moves {
        if set.slots[index].tag.is_some() {
            return Err("Two added tags would use the same number".into());
        }
        set.slots[index] = slot;
    }
    for tag in set.slots.iter_mut().filter_map(|slot| slot.tag.as_mut()) {
        match &mut tag.payload {
            TagPayload::Built(block) => references(block, &ids),
            TagPayload::Alias { tag, .. } => *tag = ids.get(tag).copied().unwrap_or(*tag),
            _ => {}
        }
    }
    Ok(ids)
}

fn references(block: &mut Block, ids: &HashMap<TagId, TagId>) {
    for fixup in &mut block.fixups {
        match &mut fixup.kind {
            FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => {
                references(child, ids)
            }
            FixupKind::TagRef(id) | FixupKind::TagId(id) | FixupKind::TagOffset { tag: id, .. } => {
                *id = ids.get(id).copied().unwrap_or(*id);
            }
            _ => {}
        }
    }
}
