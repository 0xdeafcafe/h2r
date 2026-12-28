//! Placement references are local to the level that wrote them.

use scenario_edit::{BlockKind, FieldType, Role, Scenario, Session, TagRef, layout};
use tags::repo::TagKey;

use super::{ObjectClip, PathBuf, TagId, Value, entry_position, placed_at};

/// Kept only in this editor's clipboard. A clip's level name is for display.
#[derive(Clone, Debug)]
pub(super) struct Origin {
    source: PathBuf,
    region: Option<(u64, u64)>,
    checksum: u32,
    world: u64,
    package: Option<String>,
}

impl Origin {
    pub(super) fn of(session: &Session) -> Option<Self> {
        let source = session.source()?;
        Some(Self {
            source: source.path.clone(),
            region: source.region,
            checksum: session.source_checksum()?,
            world: session.world_rev(),
            package: session.package_dir().map(str::to_owned),
        })
    }

    pub(super) fn is_current(&self, session: &Session) -> bool {
        session.source().is_some_and(|source| {
            source.path == self.source
                && source.region == self.region
                && session.source_checksum() == Some(self.checksum)
                && session.world_rev() == self.world
                && session.package_dir() == self.package.as_deref()
        })
    }
}

/// Older clips have no palette identity. They still decode, and the paste
/// checks whether the entry requires one.
pub(super) fn read_palette(value: &Value) -> Result<Option<TagKey>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let group = value["group"]
        .as_str()
        .and_then(tags::defs::parse_fourcc)
        .ok_or("palette: a tag group is required")?;
    let path = value["path"]
        .as_str()
        .filter(|path| !path.is_empty())
        .ok_or("palette: a tag path is required")?;
    Ok(Some(TagKey::new(group, path)))
}

fn tag_path(s: &Scenario, reference: TagRef) -> Option<&str> {
    if reference.is_none() {
        return None;
    }
    let info = s.tags.get(&reference.id)?;
    (info.group == reference.group)
        .then_some(info.name.as_deref())
        .flatten()
        .filter(|path| !path.is_empty())
}

pub(super) fn palette_key(s: &Scenario, kind: BlockKind, index: usize) -> Option<TagKey> {
    let def = layout::block(kind);
    let palette = def.palette.as_ref()?;
    let reference = s.object_tag(kind, index)?;
    if !palette.groups.contains(&reference.group.0) {
        return None;
    }
    Some(TagKey::new(reference.group, tag_path(s, reference)?))
}

fn palette_index(
    s: &Scenario,
    object: &ObjectClip,
    old: i16,
    same_level: bool,
) -> Result<i16, String> {
    let block = s.block(object.block);
    let noun = object.block.noun();
    if old == -1 && object.palette.is_none() {
        return Ok(-1);
    }
    let old_slot = usize::try_from(old)
        .map_err(|_| format!("The copied {noun} has an invalid palette index"))?;
    let tag = object.palette.as_ref().ok_or_else(|| {
        format!("The copied {noun} has no palette tag identity. Copy it again from a level that can name its tag")
    })?;
    if !block
        .def
        .palette
        .as_ref()
        .is_some_and(|p| p.groups.contains(&tag.group.0))
    {
        return Err(format!("The {noun} palette cannot use {tag}"));
    }

    let matches = |reference: TagRef| {
        reference.group == tag.group
            && tag_path(s, reference).is_some_and(|path| path.eq_ignore_ascii_case(&tag.path))
    };
    if same_level && block.palette.get(old_slot).copied().is_some_and(matches) {
        return Ok(old);
    }

    let mut matching = block
        .palette
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, r)| matches(r));
    let (index, reference) = matching
        .next()
        .ok_or_else(|| format!("{tag} is missing from this level's {noun} palette"))?;
    if matching.any(|(_, other)| other.id != reference.id) {
        return Err(format!(
            "This level's {noun} palette has several tags named {tag}"
        ));
    }
    i16::try_from(index)
        .map_err(|_| format!("{tag} is outside the range of this level's {noun} palette"))
}

fn word(entry: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(entry[at..at + 4].try_into().unwrap())
}

/// Drop the links that are implicit in a placement's common header.
/// Refuse links that affect how the object behaves and have no remap.
fn prepare_foreign(kind: BlockKind, entry: &mut [u8]) -> Result<(), String> {
    let def = layout::block(kind);
    let refuse = |what| {
        format!(
            "The copied {} uses {what} from its original level",
            kind.noun()
        )
    };
    for field in def.fields {
        let at = field.offset as usize;
        if field.ty == FieldType::TagRef && TagId(word(entry, at + 4)) != TagId::NULL {
            return Err(refuse(field.name));
        }
        if matches!(
            field.name,
            layout::POWER_GROUP_FIELD | layout::POSITION_GROUP_FIELD
        ) && entry[at..at + 2] != (-1i16).to_le_bytes()
        {
            return Err(refuse("a device group"));
        }
    }

    let shape = content::level_doc::shapes()
        .iter()
        .find(|shape| shape.kind == Some(kind));
    if let Some(shape) = shape {
        for &(at, name) in shape.texts {
            if word(entry, at as usize) != 0 {
                return Err(refuse(name));
            }
        }
        for &at in shape.lists {
            let at = at as usize;
            if word(entry, at) != 0 {
                return Err(refuse("pathfinding references"));
            }
            entry[at + 4..at + 8].fill(0);
        }
    }

    // Only the object placement header carries these fields. Decals use
    // the same palette role but have their own layout.
    if let Some(name) = def.field("name index") {
        if entry[0x30] > 1 {
            return Err(refuse("manual BSP placement"));
        }
        let name = name.offset as usize;
        entry[name..name + 2].copy_from_slice(&(-1i16).to_le_bytes());
        entry[0x26..0x28].fill(0); // Manual BSP mask
        entry[0x2c..0x2e].copy_from_slice(&(-1i16).to_le_bytes());
        entry[0x2e] = def.object_type.unwrap_or(0) as u8;
        entry[0x2f] = u8::from(def.object_type.is_some()); // Editor source
        entry[0x32..0x34].copy_from_slice(&(-1i16).to_le_bytes());
        if kind == BlockKind::LightFixtures {
            entry[0x28..0x2c].fill(0); // Lights have no object ID
        }
        if kind == BlockKind::Scenery {
            entry[0x58..0x5a].fill(0); // Source level's scenery ordinal
        }
    }
    if kind == BlockKind::StartingLocations {
        entry[0x12..0x14].copy_from_slice(&(-1i16).to_le_bytes()); // BSP index
    }
    Ok(())
}

/// Prepare every row before returning anything that can be added.
pub(super) fn entries_for_paste(
    s: &Scenario,
    objects: &[ObjectClip],
    at: [f32; 3],
    same_level: bool,
) -> Result<Vec<Vec<u8>>, String> {
    if objects.is_empty() {
        return Err("The clipboard has no placements".into());
    }
    for object in objects {
        let def = layout::block(object.block);
        if object.entry.len() != def.stride as usize {
            return Err(format!(
                "The copied {} does not fit this level's layout",
                object.block.noun()
            ));
        }
    }

    let mut entries = placed_at(objects, at);
    // A copy may be pasted repeatedly. Even inside its original level,
    // the ID available when it was copied may already have been taken.
    let mut ids = objects.iter().any(|o| layout::block(o.block).object_type.is_some())
        .then(|| s.object_ids());
    for (object, entry) in objects.iter().zip(&mut entries) {
        let kind = object.block;
        let def = layout::block(kind);
        if entry_position(kind, entry).is_some_and(|p| p.iter().any(|x| !x.is_finite())) {
            return Err(format!(
                "The copied {} cannot be placed at a finite position",
                kind.noun()
            ));
        }
        if let Some(field) = def.role(Role::PaletteIndex) {
            let at = field.offset as usize;
            let old = i16::from_le_bytes([entry[at], entry[at + 1]]);
            let index = palette_index(s, object, old, same_level)?;
            entry[at..at + 2].copy_from_slice(&index.to_le_bytes());
        } else if object.palette.is_some() {
            return Err(format!("The copied {} has no palette", kind.noun()));
        }
        if !same_level {
            prepare_foreign(kind, entry)?;
        }
        if let Some(ids) = ids.as_mut().filter(|_| def.object_type.is_some()) {
            ids.give(entry).map_err(|e| e.to_string())?;
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use map::{FourCC, Map};
    use scenario_edit::fixture;

    use super::*;
    use crate::app::interact::Clip;

    const WEAPONS: BlockKind = BlockKind::Weapons;
    const HERE: [f32; 3] = [12.0, 7.0, 3.0];

    fn scenario() -> Scenario {
        let map = fixture::fixture_with_spare_weapon();
        Scenario::read(&mut Map::from_reader(Cursor::new(map)).unwrap()).unwrap()
    }

    fn copied_weapon(s: &Scenario) -> ObjectClip {
        let mut entry = s.new_entry(WEAPONS, None, Some([1.0, 2.0, 3.0])).unwrap();
        entry[0x4c..0x4e].copy_from_slice(&12i16.to_le_bytes()); // Rounds left
        ObjectClip {
            block: WEAPONS,
            entry,
            map: Some("example".into()),
            palette: palette_key(s, WEAPONS, 0),
        }
    }

    fn add_weapon_slot(s: &mut Scenario, slot: u32) -> TagRef {
        let r = TagRef {
            group: FourCC(*b"weap"),
            id: fixture::id(slot),
        };
        s.blocks
            .iter_mut()
            .find(|block| block.def.kind == WEAPONS)
            .unwrap()
            .palette
            .push(r);
        r
    }

    #[test]
    fn paste_looks_up_the_full_palette_tag_and_preserves_placement_values() {
        let s = scenario();
        let clip = copied_weapon(&s);
        assert_eq!(
            clip.palette.as_ref().unwrap().path,
            "objects\\test\\blaster"
        );
        let mut target = scenario();
        target.tags.get_mut(&fixture::id(2)).unwrap().name = Some("other\\blaster".into());
        target.tags.get_mut(&fixture::id(3)).unwrap().name = Some("Objects\\Test\\Blaster".into());
        add_weapon_slot(&mut target, 3);

        // A clip round-tripped through the API has no trusted local provenance.
        let restored = Clip::from_json(&Clip::Objects(vec![clip.clone()]).to_json()).unwrap();
        assert_eq!(restored, Clip::Objects(vec![clip.clone()]));
        let Clip::Objects(objects) = restored else {
            unreachable!()
        };
        let entries = entries_for_paste(&target, &objects, HERE, false).unwrap();
        assert_eq!(entries[0][..2], 1i16.to_le_bytes());
        assert_eq!(entry_position(WEAPONS, &entries[0]), Some(HERE));
        assert_eq!(entries[0][0x4c..0x4e], 12i16.to_le_bytes());
        assert_eq!(target.block(WEAPONS).palette.len(), 2);

        // Even a local copy is remapped if its old slot now names something else.
        let local = entries_for_paste(&target, &objects, HERE, true).unwrap();
        assert_eq!(local[0][..2], 1i16.to_le_bytes());
    }

    #[test]
    fn a_matching_tag_id_must_also_have_the_right_group_and_full_path() {
        let s = scenario();
        let clip = copied_weapon(&s);
        let mut target = scenario();
        target.tags.get_mut(&fixture::id(2)).unwrap().name = Some("other\\blaster".into());
        let why = entries_for_paste(&target, std::slice::from_ref(&clip), HERE, false).unwrap_err();
        assert!(
            why.contains("missing from this level's weapon palette"),
            "{why}"
        );

        let tag = target.tags.get_mut(&fixture::id(2)).unwrap();
        tag.name = Some("objects\\test\\blaster".into());
        tag.group = FourCC(*b"vehi");
        assert!(entries_for_paste(&target, &[clip.clone()], HERE, false).is_err());

        let mut wrong_group = clip;
        wrong_group.palette.as_mut().unwrap().group = FourCC(*b"vehi");
        let why = entries_for_paste(&s, &[wrong_group], HERE, false).unwrap_err();
        assert!(why.contains("weapon palette cannot use"), "{why}");
    }

    #[test]
    fn duplicate_slots_for_one_tag_work_but_distinct_matching_tags_are_ambiguous() {
        let mut s = scenario();
        let clip = copied_weapon(&s);
        add_weapon_slot(&mut s, 2);
        let entries = entries_for_paste(&s, std::slice::from_ref(&clip), HERE, false).unwrap();
        assert_eq!(entries[0][..2], 0i16.to_le_bytes());

        s.tags.get_mut(&fixture::id(3)).unwrap().name =
            clip.palette.as_ref().map(|tag| tag.path.clone());
        add_weapon_slot(&mut s, 3);
        let why = entries_for_paste(&s, std::slice::from_ref(&clip), HERE, false).unwrap_err();
        assert!(why.contains("several tags named"), "{why}");

        let mut local = clip;
        local.entry[..2].copy_from_slice(&1i16.to_le_bytes());
        let entries = entries_for_paste(&s, &[local], HERE, true).unwrap();
        assert_eq!(entries[0][..2], 1i16.to_le_bytes());
    }

    #[test]
    fn legacy_indices_and_malformed_rows_do_not_get_pasted() {
        let s = scenario();
        let clip = copied_weapon(&s);
        let mut json = Clip::Objects(vec![clip.clone()]).to_json();
        json["objects"][0]
            .as_object_mut()
            .unwrap()
            .remove("palette");
        let Clip::Objects(legacy) = Clip::from_json(&json).unwrap() else {
            unreachable!()
        };
        let why = entries_for_paste(&s, &legacy, HERE, false).unwrap_err();
        assert!(why.contains("no palette tag identity"), "{why}");
        json["objects"][0]["palette"] = serde_json::json!({"group": "weap"});
        assert!(Clip::from_json(&json).is_err());

        let mut no_tag = legacy[0].clone();
        no_tag.entry[..2].copy_from_slice(&(-1i16).to_le_bytes());
        let entries = entries_for_paste(&s, std::slice::from_ref(&no_tag), HERE, false).unwrap();
        assert_eq!(entries[0][..2], (-1i16).to_le_bytes());
        no_tag.entry[..2].copy_from_slice(&(-2i16).to_le_bytes());
        assert!(entries_for_paste(&s, &[no_tag], HERE, false).is_err());

        let mut short = clip.clone();
        short.entry.pop();
        assert!(entries_for_paste(&s, &[clip.clone(), short], HERE, false).is_err());
        assert!(entries_for_paste(&s, &[], HERE, false).is_err());

        let mut invalid_position = clip;
        invalid_position.entry[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(entries_for_paste(&s, &[invalid_position], HERE, false).is_err());
    }

    #[test]
    fn a_local_paste_allocates_ids_for_the_whole_selection() {
        let s = scenario();
        let clip = copied_weapon(&s);
        let rows = entries_for_paste(&s, &[clip.clone(), clip], HERE, true).unwrap();
        assert_ne!(word(&rows[0], 0x28), word(&rows[1], 0x28));
    }

    #[test]
    fn foreign_placements_cannot_reuse_level_links_or_object_ids() {
        let s = scenario();
        let mut weapon = copied_weapon(&s);
        weapon.entry[2..4].copy_from_slice(&2i16.to_le_bytes()); // Object name
        weapon.entry[0x2c..0x2e].copy_from_slice(&3i16.to_le_bytes()); // Origin BSP
        weapon.entry[0x32..0x34].copy_from_slice(&4i16.to_le_bytes()); // Folder
        let rows = entries_for_paste(&s, &[weapon.clone(), weapon], HERE, false).unwrap();
        for row in &rows {
            for at in [2, 0x2c, 0x32] {
                assert_eq!(row[at..at + 2], (-1i16).to_le_bytes());
            }
        }
        assert_ne!(word(&rows[0], 0x28), word(&rows[1], 0x28));

        let block = BlockKind::NetgameEquipment;
        let item = ObjectClip {
            block,
            entry: s.new_entry(block, Some(0), None).unwrap(),
            map: Some("example".into()),
            palette: None,
        };
        let why = entries_for_paste(&s, std::slice::from_ref(&item), HERE, false).unwrap_err();
        assert!(why.contains("uses item from its original level"), "{why}");
        assert!(entries_for_paste(&s, &[item], HERE, true).is_ok());

        let mut scenery = s.new_entry(BlockKind::Scenery, None, None).unwrap();
        scenery[0x34] = 1;
        assert!(
            prepare_foreign(BlockKind::Scenery, &mut scenery)
                .unwrap_err()
                .contains("variant")
        );
        scenery[0x34] = 0;
        scenery[0x50] = 1;
        assert!(
            prepare_foreign(BlockKind::Scenery, &mut scenery)
                .unwrap_err()
                .contains("pathfinding")
        );
        scenery[0x50] = 0;
        scenery[0x30] = 2;
        assert!(
            prepare_foreign(BlockKind::Scenery, &mut scenery)
                .unwrap_err()
                .contains("manual BSP")
        );

        let mut control = s.new_entry(BlockKind::Controls, None, None).unwrap();
        control[0x34..0x36].copy_from_slice(&0i16.to_le_bytes());
        assert!(
            prepare_foreign(BlockKind::Controls, &mut control)
                .unwrap_err()
                .contains("device group")
        );
    }
}
