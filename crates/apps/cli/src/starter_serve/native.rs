//! An Incursion-only served map. Keep the starter cache usable by explicit
//! variants and tools, and add the kit only after the installed store is ready.
use super::{INCURSION, Template, dir};
use anyhow::{Context, Result, anyhow};
use content::store::write_atomic;
use firefight_kit::{EliteRows, open};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub(super) fn directory(data: &Path) -> PathBuf {
    data.join("incursion-native-map")
}

fn key(base: &[u8], unit: &str, rows: &EliteRows) -> String {
    let mut hash = Sha256::new();
    hash.update(b"incursion-open-v2");
    hash.update(starter_map::VERSION.to_le_bytes());
    hash.update(firefight_kit::KIT_VERSION.to_le_bytes());
    hash.update(Sha256::digest(base));
    hash.update(Sha256::digest(unit.as_bytes()));
    for (name, bytes) in &rows.rows {
        hash.update(Sha256::digest(name.as_bytes()));
        hash.update(Sha256::digest(bytes));
    }
    format!("{:x}", hash.finalize())
}

// Bind the cache to the installed donor variant, character roots and actual
// bipeds. The map hash separately checks the complete packed result.
fn campaign_key(base_key: &str, tree: &Path) -> Result<(String, Vec<&'static str>)> {
    use tags::repo::{TagKey, TagRepo};
    let repo = TagRepo::for_map(tree, open::CAMPAIGN_DONOR)?;
    let mut hash = Sha256::new();
    hash.update(b"incursion-campaign-outskirts-v9");
    hash.update((open::CAMPAIGN_SLOTS as u32).to_le_bytes());
    let mut expected = Vec::new();
    // The optional crate can become available after a partial tag install.
    // Treat its absence as a distinct input, so it never pins a stale kit.
    hash.update(open::SUPPLY_DONOR.as_bytes());
    hash.update(open::SUPPLY_CRATE.as_bytes());
    let manifest = tree
        .join("maps")
        .join(format!("{}.txt", open::SUPPLY_DONOR));
    let supply = std::fs::read(manifest).ok().and_then(|index| {
        hash.update(Sha256::digest(index));
        TagRepo::for_map(tree, open::SUPPLY_DONOR).ok()
    });
    let tag = TagKey::new(map::FourCC(*b"bloc"), open::SUPPLY_CRATE);
    match supply.as_ref().and_then(|r| r.file(&tag).ok().flatten()) {
        Some(bytes) => {
            expected.push("supply");
            hash.update(Sha256::digest(bytes));
        }
        None => hash.update(b"supply-unavailable"),
    }
    hash.update(base_key.as_bytes());
    hash.update(open::CAMPAIGN_DONOR.as_bytes());
    hash.update(Sha256::digest(std::fs::read(
        tree.join("maps")
            .join(format!("{}.txt", open::CAMPAIGN_DONOR)),
    )?));
    for (name, path, body, _) in open::CAMPAIGN {
        hash.update(name.as_bytes());
        for (group, path) in [(*b"char", path), (*b"bipd", body)] {
            let tag = TagKey::new(map::FourCC(group), path);
            let bytes = repo
                .file(&tag)?
                .with_context(|| format!("missing {name} campaign tag {path}"))?;
            hash.update(Sha256::digest(bytes));
        }
    }
    for group in open::EQUIPMENT {
        hash.update(group.name.as_bytes());
        hash.update(group.donor.as_bytes());
        let donor = match group.donor {
            open::CAMPAIGN_DONOR => Some(&repo),
            open::SUPPLY_DONOR => supply.as_ref(),
            _ => None,
        };
        let mut installed = true;
        for &(kind, path) in group.roots {
            hash.update(kind.0);
            hash.update(path.as_bytes());
            match donor.and_then(|r| r.file(&TagKey::new(kind, path)).ok().flatten()) {
                Some(bytes) => hash.update(Sha256::digest(bytes)),
                None => {
                    installed = false;
                    hash.update(b"unavailable");
                }
            }
        }
        if installed {
            expected.push(group.name);
        }
    }
    Ok((format!("{:x}", hash.finalize()), expected))
}

fn receipt(key: &str, map: &[u8]) -> String {
    format!("{key} {:x}\n", Sha256::digest(map))
}

/// Keep verification independent of window, controller, import and boot
/// setup. Only the installed kit is read from the optional second root.
pub(crate) fn prepare_only(args: &[String]) -> Result<()> {
    let (mut data, mut kit, mut level, mut disc) = (None, None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|s| !s.is_empty() && !s.starts_with('-'))
                .with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--prepare-only" => {}
            "--level" if level.is_none() => level = Some(value()?.as_str()),
            "--data" if data.is_none() => data = Some(PathBuf::from(value()?)),
            "--kit-data" if kit.is_none() => kit = Some(PathBuf::from(value()?)),
            path if !path.starts_with('-') && disc.is_none() => disc = Some(PathBuf::from(path)),
            _ => anyhow::bail!("unsupported or repeated --prepare-only argument {arg}"),
        }
    }
    anyhow::ensure!(
        level.and_then(super::playable) == Some(INCURSION),
        "--prepare-only requires --level incursion"
    );
    let data = data.context("--prepare-only requires explicit --data PATH for the map cache")?;
    let disc = disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .context("give the disc path or set H2_DISC")?;
    anyhow::ensure!(disc.exists(), "missing Incursion disc {}", disc.display());
    super::prepare("play", INCURSION, &disc, &data, true, true)?
        .context("missing Incursion starter")?;
    prepare(&data, kit.as_deref().unwrap_or(&data))
}

pub(crate) fn prepare(data: &Path, kit_data: &Path) -> Result<()> {
    let template = Template::named(INCURSION).map_err(|e| anyhow!("{e}"))?;
    // Keep the kit's Elite class on its own biped and animation graph.
    let unit = open::ELITE_UNIT;
    let file = format!("{}.map", template.multiplayer.base);
    let starter = dir(INCURSION, data).join(&file);
    let base = std::fs::read(&starter).with_context(|| format!("reading {}", starter.display()))?;
    let tree = boot::store_status::root(kit_data);
    let rows = EliteRows::from_tree(&tree)
        .map_err(anyhow::Error::msg)
        .with_context(|| {
            format!(
                "Incursion class_unavailable in {}. Use the installed data root containing tags",
                tree.display()
            )
        })?;
    let (input, expected) = campaign_key(&key(&base, unit, &rows), &tree).with_context(|| {
        format!(
            "Incursion campaign classes unavailable in {}",
            tree.display()
        )
    })?;
    let output = directory(data).join(file);
    let stamp = output.with_extension("stamp");
    if let Ok(saved) = std::fs::read_to_string(&stamp)
        && saved.starts_with(&input)
        && let Ok(bytes) = std::fs::read(&output)
        && saved == receipt(&input, &bytes)
        && open::validate_campaign(&bytes, INCURSION).is_ok()
    {
        let equipment = open::inventory(&bytes)?.join(", ");
        eprintln!(
            "play: verified cached Incursion Open kit {} ({} slots, 8 starts each, campaign Marine, Elite and Grunt, ramp and stores orders, {equipment}, input {input})",
            output.display(),
            open::CAMPAIGN_SLOTS
        );
        return Ok(());
    }

    let built = open::build_campaign(&base, INCURSION, &rows, &tree).with_context(|| {
        format!(
            "building Incursion Open kit from {} and {}",
            starter.display(),
            tree.display()
        )
    })?;
    let bytes = starter_map::incursion::pack(&built)
        .map_err(anyhow::Error::msg)
        .context("packing Incursion navigation")?;
    open::validate_campaign(&bytes, INCURSION).context("checking packed Incursion Open kit")?;
    write_atomic(&output, &bytes).with_context(|| format!("saving {}", output.display()))?;
    let saved =
        std::fs::read(&output).with_context(|| format!("reading back {}", output.display()))?;
    anyhow::ensure!(
        saved == bytes,
        "Incursion cache readback differs at {}",
        output.display()
    );
    let inventory = open::inventory(&saved)?;
    // A donor can have a manifest and root but lack a model, sound or raw
    // resource. A usable partial build must not pin that omission after repair.
    let reusable = expected.iter().all(|name| inventory.contains(name));
    let key = if reusable { &input } else { "partial" };
    write_atomic(&stamp, receipt(key, &saved).as_bytes())
        .with_context(|| format!("saving {}", stamp.display()))?;
    let equipment = inventory.join(", ");
    eprintln!(
        "play: built and verified Incursion Open kit {} ({} slots, 8 starts each, campaign Marine, Elite and Grunt, ramp and stores orders, {equipment}, input {input})",
        output.display(),
        open::CAMPAIGN_SLOTS
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_donor_manifest_without_the_marine_cannot_reuse_a_cached_kit() {
        let tree = firefight_kit::testkit::Tree::new();
        let repo = tags::repo::TagRepo::open(tree.path()).unwrap();
        repo.write_manifest(&tags::repo::store::Manifest {
            map: open::CAMPAIGN_DONOR.into(),
            ..Default::default()
        })
        .unwrap();
        let error = campaign_key("fixture", tree.path()).unwrap_err();
        assert!(
            error.to_string().contains("missing marine campaign tag"),
            "{error:#}"
        );
    }

    #[test]
    fn incursion_keeps_the_kit_elite_separate_from_the_player() {
        let template = Template::named(INCURSION).unwrap();
        assert_ne!(template.multiplayer.biped, open::ELITE_UNIT);
        let kept = template.multiplayer.kept().unwrap();
        assert!(
            kept.iter()
                .any(|tag| tag.group.0 == *b"bipd" && tag.path == open::ELITE_UNIT)
        );
    }

    #[test]
    fn preparation_refuses_implicit_data_other_maps_and_launch_options() {
        for args in [
            &["--level", "incursion"][..],
            &["--level", "other", "--data", "cache"],
            &["--level", "incursion", "--data", "cache", "--editor"],
            &["--level", "incursion", "--data", "cache", "--kit-data"],
        ] {
            let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            assert!(prepare_only(&args).is_err());
        }
    }

    #[test]
    fn the_stamp_binds_both_installed_inputs_and_packed_output() {
        let mut rows = EliteRows {
            source: "fixture".into(),
            rows: vec![("movement", vec![1])],
        };
        let original = key(b"pad", "configured", &rows);
        assert_ne!(original, key(b"other", "configured", &rows));
        assert_ne!(original, key(b"pad", "other", &rows));
        rows.rows[0].1[0] = 2;
        assert_ne!(original, key(b"pad", "configured", &rows));
        assert_ne!(
            receipt(&original, b"packed"),
            receipt(&original, b"partial")
        );
    }
}
