//! Source projectile flight on host donor bodies, with borrowed damage/effects.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_tags::Tag;
use h1_store::{Built, Refs};
use map::{
    FourCC, TagId,
    build::{Block, FixupKind},
};
use tags::repo::{TagFormat, TagKey, TagRepo, TagSource};

use crate::{
    assets::Assets,
    objects::{ObjectReport, materialize},
};

const BARRELS: u32 = 0x2d0;
const BARREL_STRIDE: usize = 0xec;
const PROJECTILE_GROUP: usize = 0x8c;
const PROJECTILE_DATUM: u32 = 0x90;

/// Convert each source barrel's projectile before publishing its weapon.
///
/// The datum relocation alone changes. The canonical group word stays `proj`,
/// and the projectile's model, damage, effects and material responses stay the
/// explicitly reported donor's. `installed` is shared across the import, so a
/// repeated source path is read and converted only once. A different donor for
/// the same source identity is refused instead of changing its dependencies.
pub(crate) fn fill(
    assets: &mut Assets,
    repo: &mut TagRepo,
    source_weapon: &Tag,
    weapon: &mut Block,
    weapon_refs: &mut Refs,
    installed: &mut BTreeMap<TagKey, TagKey>,
) -> Result<Vec<(Built, ObjectReport)>, String> {
    if source_weapon.group != "weap" {
        return Err(format!("expected source weap, got {}", source_weapon.group));
    }
    let source_barrels = source_weapon
        .root
        .block("barrels")
        .ok_or("source weapon lacks barrels")?;
    if source_barrels.is_empty() {
        return Err("source weapon has no projectile barrels".into());
    }
    let mut barrels = barrel_block(weapon, source_barrels.len())?.clone();
    let mut imported = installed.clone();
    let mut outputs = Vec::new();
    for (i, source_barrel) in source_barrels.iter().enumerate() {
        let source_reference = source_barrel
            .reference("projectile")
            .ok_or_else(|| format!("source barrel {i} has no projectile reference"))?;
        if source_reference.group != "proj" {
            return Err(format!(
                "source barrel {i} projectile has group {:?}",
                source_reference.group
            ));
        }
        let source_path = normalized_path(&source_reference.path)?;
        let key = TagKey::new(
            FourCC(*b"proj"),
            format!("{}{source_path}", crate::GAME.prefix()),
        );
        let base = i * BARREL_STRIDE;
        let donor_key = donor_key(&barrels, base, weapon_refs)?;
        if needs_import(&imported, &key, &donor_key)? {
            let suffix = format!("{}-projectile.uasset", source_path.replace('\\', "/"));
            let source = assets.tag(source_reference)?;
            let donor = repo
                .read(&donor_key)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("missing projectile donor {donor_key}"))?;
            let tree = donor
                .tree()
                .ok_or_else(|| format!("{donor_key}: projectile donor is an alias"))?;
            if tree.format != TagFormat::Halo2 {
                return Err(format!("{donor_key}: expected canonical host projectile"));
            }
            let mut refs = Refs::new();
            let root = materialize(tree, 0, &mut refs, &mut BTreeSet::new())?;
            let converted = campaign_evolved_convert::weapon::projectile(&source, &root)
                .map_err(|e| format!("{source_path}: {e}"))?;
            if converted.copied.is_empty() {
                return Err(format!(
                    "{source_path}: no source projectile fields converted"
                ));
            }
            let raws = tree
                .raws
                .iter()
                .map(|raw| {
                    repo.raw(raw)
                        .map(|bytes| (bytes, 0x200))
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let built = Built::new_in(
                crate::GAME,
                key.clone(),
                &converted.block,
                &raws,
                None,
                &refs,
                None,
            )
            .map_err(|e| e.to_string())?;
            let report = ObjectReport {
                group: "proj".into(),
                path: key.path.clone(),
                source: suffix,
                donor: donor_key.path.clone(),
                applied: converted.copied,
                gaps: converted.gaps,
                behavior_home: "halo2",
                capabilities: BTreeMap::from([(
                    "projectile.flight",
                    "host/owed: canonical source velocity, gravity, range and timer tuning; host flight step",
                )]),
                variant: None,
            };
            outputs.push((built, report));
            imported.insert(key.clone(), donor_key);
        }
        replace_datum(&mut barrels, base, weapon_refs.id(&key))?;
    }
    // Leave the caller's weapon unchanged if any source or donor fails above.
    let fixup = weapon
        .fixups
        .iter_mut()
        .find(|f| f.offset == BARRELS)
        .expect("validated barrel block");
    let FixupKind::Block { child, .. } = &mut fixup.kind else {
        unreachable!("validated barrel kind")
    };
    *child = barrels;
    *installed = imported;
    Ok(outputs)
}

fn needs_import(
    installed: &BTreeMap<TagKey, TagKey>,
    key: &TagKey,
    donor: &TagKey,
) -> Result<bool, String> {
    match installed.get(key) {
        None => Ok(true),
        Some(previous) if previous == donor => Ok(false),
        Some(previous) => Err(format!(
            "{key}: repeated source projectile uses incompatible donors {previous} and {donor}"
        )),
    }
}

fn normalized_path(path: &str) -> Result<String, String> {
    if path.is_empty() || path.starts_with(['/', '\\']) || path.contains(':') || path.contains('\0')
    {
        return Err(format!("invalid source projectile path {path:?}"));
    }
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    if normalized.starts_with(crate::GAME.prefix())
        || normalized
            .split('\\')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!("invalid source projectile path {path:?}"));
    }
    Ok(normalized)
}

fn barrel_block(weapon: &Block, count: usize) -> Result<&Block, String> {
    let mut found = weapon.fixups.iter().filter(|f| f.offset == BARRELS);
    let fixup = found
        .next()
        .ok_or("weapon has no materialized canonical barrels")?;
    if found.next().is_some() {
        return Err("weapon has duplicate barrel relocations".into());
    }
    let FixupKind::Block {
        count: donor_count,
        child,
    } = &fixup.kind
    else {
        return Err("weapon barrels are not a materialized block".into());
    };
    let expected = count
        .checked_mul(BARREL_STRIDE)
        .ok_or("barrel size overflow")?;
    if *donor_count as usize != count || child.bytes.len() != expected {
        return Err("source and canonical barrel topology differ".into());
    }
    Ok(child)
}

fn donor_key(barrels: &Block, base: usize, refs: &Refs) -> Result<TagKey, String> {
    let group_bytes = barrels
        .bytes
        .get(base + PROJECTILE_GROUP..base + PROJECTILE_GROUP + 4)
        .ok_or("barrel lacks projectile group word")?;
    if group_bytes != FourCC(*b"proj").as_u32().to_le_bytes() {
        return Err("canonical barrel projectile group is not proj".into());
    }
    let offset = u32::try_from(base).map_err(|_| "barrel offset overflow")? + PROJECTILE_DATUM;
    let mut found = barrels.fixups.iter().filter(|f| f.offset == offset);
    let fixup = found
        .next()
        .ok_or("canonical projectile datum is not relocated")?;
    if found.next().is_some() {
        return Err("canonical projectile datum has duplicate relocations".into());
    }
    let FixupKind::TagId(id) = &fixup.kind else {
        return Err("canonical projectile datum is not a tag-id relocation".into());
    };
    let key = refs
        .key(*id)
        .ok_or("canonical projectile datum is unresolved")?;
    if key.group != FourCC(*b"proj") {
        return Err(format!(
            "canonical projectile datum names {key}, expected proj"
        ));
    }
    Ok(key.clone())
}

fn replace_datum(barrels: &mut Block, base: usize, id: TagId) -> Result<(), String> {
    let offset = u32::try_from(base).map_err(|_| "barrel offset overflow")? + PROJECTILE_DATUM;
    let fixup = barrels
        .fixups
        .iter_mut()
        .find(|f| f.offset == offset)
        .ok_or("canonical projectile datum is not relocated")?;
    if !matches!(fixup.kind, FixupKind::TagId(_)) {
        return Err("canonical projectile datum is not a tag-id relocation".into());
    }
    fixup.kind = FixupKind::TagId(id);
    barrels.share = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_source_identity_skips_repeat_conversion_and_refuses_a_different_donor() {
        let source_key = |path| {
            TagKey::new(
                FourCC(*b"proj"),
                format!("{}{}", crate::GAME.prefix(), normalized_path(path).unwrap()),
            )
        };
        let first = source_key("Objects/Weapons/Bullet");
        let repeated = source_key(r"objects\weapons\bullet");
        let donor = TagKey::new(FourCC(*b"proj"), r"objects\donor_bullet");
        let different = TagKey::new(FourCC(*b"proj"), r"objects\different_donor_bullet");
        let mut installed = BTreeMap::new();
        assert!(needs_import(&installed, &first, &donor).unwrap());
        installed.insert(first, donor.clone());
        assert!(!needs_import(&installed, &repeated, &donor).unwrap());
        assert!(
            needs_import(&installed, &repeated, &different)
                .unwrap_err()
                .contains("incompatible donors")
        );
        assert_eq!(installed.len(), 1);
        assert_eq!(installed.get(&repeated), Some(&donor));
    }

    #[test]
    fn source_paths_are_relative_normalized_and_cannot_escape_the_namespace() {
        assert_eq!(
            normalized_path(r"Objects\Weapons\Rifle/Bullet").unwrap(),
            r"objects\weapons\rifle\bullet"
        );
        for path in [
            "",
            "/objects/bullet",
            r"\objects\bullet",
            r"C:\objects\bullet",
            ".",
            "..",
            "objects/../bullet",
            "objects/./bullet",
            "objects//bullet",
            "objects/bullet/",
            "campaign-evolved/objects/bullet",
            "objects\0/bullet",
        ] {
            assert!(normalized_path(path).is_err(), "accepted {path:?}");
        }
    }

    #[test]
    fn projectile_datum_rebind_keeps_the_group_and_other_barrel_references() {
        let mut refs = Refs::new();
        let donor = TagKey::new(FourCC(*b"proj"), r"objects\donor_bullet");
        let imported = TagKey::new(FourCC(*b"proj"), r"campaign-evolved\objects\source_bullet");
        let damage = TagKey::new(FourCC(*b"jpt!"), r"objects\donor_damage");
        let mut barrels = Block::zeroed(BARREL_STRIDE * 2).shared(7);
        for base in [0, BARREL_STRIDE] {
            barrels.put_u32(base + PROJECTILE_GROUP, FourCC(*b"proj").as_u32());
            barrels.tag_id(base as u32 + PROJECTILE_DATUM, refs.id(&donor));
            barrels.tag_id(base as u32 + 0x98, refs.id(&damage));
        }
        assert_eq!(donor_key(&barrels, BARREL_STRIDE, &refs).unwrap(), donor);
        let before = barrels.bytes.clone();
        replace_datum(&mut barrels, BARREL_STRIDE, refs.id(&imported)).unwrap();
        assert_eq!(barrels.bytes, before);
        assert_eq!(donor_key(&barrels, 0, &refs).unwrap(), donor);
        assert_eq!(donor_key(&barrels, BARREL_STRIDE, &refs).unwrap(), imported);
        assert_eq!(barrels.share, None);
        let FixupKind::TagId(id) = barrels.fixups[3].kind else {
            panic!("damage ref")
        };
        assert_eq!(refs.key(id), Some(&damage));
    }

    #[test]
    fn projectile_wiring_refuses_wrong_group_missing_datums_and_topology() {
        let mut weapon = Block::zeroed(0x31c);
        weapon.block(BARRELS, 1, Block::zeroed(BARREL_STRIDE));
        assert!(barrel_block(&weapon, 2).is_err());
        let child = barrel_block(&weapon, 1).unwrap();
        assert!(donor_key(child, 0, &Refs::new()).is_err());
        let mut child = child.clone();
        child.put_u32(PROJECTILE_GROUP, FourCC(*b"proj").as_u32());
        assert!(
            donor_key(&child, 0, &Refs::new())
                .unwrap_err()
                .contains("not relocated")
        );
        let mut refs = Refs::new();
        let wrong = refs.id(&TagKey::new(FourCC(*b"weap"), "wrong"));
        child.tag_id(PROJECTILE_DATUM, wrong);
        assert!(
            donor_key(&child, 0, &refs)
                .unwrap_err()
                .contains("expected proj")
        );
    }
}
