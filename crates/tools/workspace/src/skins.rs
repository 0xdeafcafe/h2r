//! Skin files, the `skin` item (docs/game/adding-ui.md, "Scroll arrows").
//!
//! A skin of ours is a copy of a skin of the map with its scroll arrows
//! moved ([`game::ui_kit::skin`]). The item adds the copy as a new `skin`
//! tag and appends it to the shared UI globals' skins (`wigl +0x138`), so
//! its index is the map's skin count at that point and a list names it
//! with `set_list_skin`. The map's own skins keep their indices.

use game::ui_kit::skin::{self, GLOBALS_SKINS, SKIN_ELEMENT, SkinFile};
use map::build::{Block, Fixup, FixupKind};
use tags::ui::{SHARED_GLOBALS, SKIN};

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn file(job: &Job<'_>) -> Result<SkinFile, Failure> {
    let source = job.item.source.as_deref().ok_or("expected a skin file")?;
    let text = std::str::from_utf8(job.source).map_err(|e| e.to_string())?;
    let name = source
        .strip_suffix(".yaml")
        .ok_or("expected a skin YAML file")?;
    Ok(skin::parse(name, text)?)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    file(job).map(|_| ())
}

/// The globals' skins block: its count and elements, made when the tag
/// has none.
fn skins_block(root: &mut Block) -> Result<(&mut u32, &mut Block), String> {
    let at = GLOBALS_SKINS as usize;
    if root.bytes.len() < at + 8 {
        return Err("the shared UI globals have no skins block".into());
    }
    let stored = u32::from_le_bytes([
        root.bytes[at],
        root.bytes[at + 1],
        root.bytes[at + 2],
        root.bytes[at + 3],
    ]);
    if !root.fixups.iter().any(|f| f.offset == GLOBALS_SKINS) {
        if stored != 0 {
            return Err("the globals' skins are another tag's or have no address".into());
        }
        root.fixups.push(Fixup {
            offset: GLOBALS_SKINS,
            kind: FixupKind::Block {
                count: 0,
                child: Block::zeroed(0),
            },
        });
    }
    root.fixups
        .iter_mut()
        .find_map(|f| match &mut f.kind {
            FixupKind::Block { count, child } if f.offset == GLOBALS_SKINS => Some((count, child)),
            _ => None,
        })
        .ok_or_else(|| "the globals' skins are not in the tag's own bytes".to_owned())
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let file = file(job)?;
    let from = cx
        .find(&Cx::key(SKIN, &file.from))
        .ok_or_else(|| format!("the map has no skin tag {}", file.from))?;
    let mut copy = cx.read_block(from)?;
    skin::set_arrows(&mut copy, file.arrows)?;

    let globals = cx
        .set
        .slots
        .iter()
        .find_map(|slot| {
            let tag = slot.tag.as_ref()?;
            (tag.group == SHARED_GLOBALS).then_some(tag.id)
        })
        .ok_or("the map has no shared UI globals (wigl)")?;
    let globals_key = Cx::key(
        SHARED_GLOBALS,
        cx.set.slots[globals.index()]
            .name
            .as_deref()
            .ok_or("the shared UI globals have no name")?,
    );
    let mut root = cx.read_block(globals)?;
    let (count, skins) = skins_block(&mut root)?;
    let index = *count;
    if let Some(want) = file.index
        && i64::from(want) != i64::from(index)
    {
        return Err(format!(
            "skin {}: the map has {index} skins, so it would be skin {index}; the file says {want}",
            file.name
        )
        .into());
    }

    let id = cx.add_tag(&Cx::key(SKIN, &file.name), copy)?;
    skins.share = None;
    skins.bytes.extend_from_slice(&[0; SKIN_ELEMENT]);
    skins.fixups.push(Fixup {
        offset: index * SKIN_ELEMENT as u32,
        kind: FixupKind::TagRef(id),
    });
    *count += 1;
    cx.touch(globals)?;
    cx.write_block(globals, &globals_key, root)?;
    cx.set.check_tag_memory = false;
    Ok(())
}
