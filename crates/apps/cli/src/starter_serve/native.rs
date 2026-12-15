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
    hash.update(b"incursion-open-v1");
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
    let input = key(&base, unit, &rows);
    let output = directory(data).join(file);
    let stamp = output.with_extension("stamp");
    if let Ok(saved) = std::fs::read_to_string(&stamp)
        && saved.starts_with(&input)
        && let Ok(bytes) = std::fs::read(&output)
        && saved == receipt(&input, &bytes)
        && open::validate(&bytes, INCURSION, unit).is_ok()
    {
        eprintln!(
            "play: verified cached Incursion Open kit {} (16 slots, 8 starts each, 1 installed class, no zones or orders, input {input})",
            output.display()
        );
        return Ok(());
    }

    let built = open::build(&base, INCURSION, unit, &rows).with_context(|| {
        format!(
            "building Incursion Open kit from {} and {}",
            starter.display(),
            tree.display()
        )
    })?;
    let bytes = starter_map::incursion::pack(&built)
        .map_err(anyhow::Error::msg)
        .context("packing Incursion navigation")?;
    open::validate(&bytes, INCURSION, unit).context("checking packed Incursion Open kit")?;
    write_atomic(&output, &bytes).with_context(|| format!("saving {}", output.display()))?;
    let saved =
        std::fs::read(&output).with_context(|| format!("reading back {}", output.display()))?;
    anyhow::ensure!(
        saved == bytes,
        "Incursion cache readback differs at {}",
        output.display()
    );
    write_atomic(&stamp, receipt(&input, &saved).as_bytes())
        .with_context(|| format!("saving {}", stamp.display()))?;
    eprintln!(
        "play: built and verified Incursion Open kit {} (16 slots, 8 starts each, 1 installed class, no zones or orders, input {input})",
        output.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
