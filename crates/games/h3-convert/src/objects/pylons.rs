//! The Xbox object_set_shield accepts a fraction, clamped to 1. Preserve
//! the script's absolute capacities in the two difficulty-specific models.
//! Only the object and model differ. All geometry and collision stay shared.
use super::*;
use h3_map::campaign::scripts::cortana::rescue::reactor::{CRATE_PATH, HIGHER};

pub(crate) fn variant(key: &TagKey, difficulty: &str) -> TagKey {
    TagKey::new(key.group, format!("{}_{}", key.path, difficulty))
}

pub(super) fn extend(tags: &mut Vec<Out>, prefix: &str, source: &TagKey) -> Result<()> {
    if *source != key(prefix, FourCC(*b"bloc"), CRATE_PATH) {
        return Ok(());
    }
    let bad = || invalid("cannot specialize the Cortana pylon shield");
    let object = tags
        .first()
        .filter(|o| o.key == *source)
        .ok_or_else(bad)?
        .clone();
    let model = tags
        .iter()
        .find(|t| t.key.group.0 == *b"hlmt")
        .ok_or_else(bad)?
        .clone();
    for (difficulty, max) in HIGHER {
        let mut body = object.clone();
        let mut hlmt = model.clone();
        body.key = variant(&body.key, difficulty);
        hlmt.key = variant(&hlmt.key, difficulty);
        let mut changed = false;
        let datum = body.refs.id(&hlmt.key);
        for field in &mut body.root.fixups {
            if let FixupKind::TagRef(id) = &mut field.kind
                && body.refs.key(*id) == Some(&model.key)
            {
                *id = datum;
                changed = true;
            }
        }
        let damage = hlmt
            .root
            .fixups
            .iter_mut()
            .find(|f| f.offset == 0x60)
            .ok_or_else(bad)?;
        let FixupKind::Block { count: 1, child } = &mut damage.kind else {
            return Err(bad());
        };
        if !changed || child.bytes.get(0x8c..0x90) != Some(&60f32.to_le_bytes()[..]) {
            return Err(bad());
        }
        child.put_f32(0x8c, max as f32);
        tags.extend([body, hlmt]);
    }
    Ok(())
}
