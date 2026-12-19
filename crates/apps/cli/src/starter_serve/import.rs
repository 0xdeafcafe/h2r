//! A starter's `import`: tags of other disc maps added to its built map,
//! each with what it reaches that the map lacks, read from the tag tree
//! (`<data>/tags`, made by `h2 tags extract`) as its donor map had it
//! (`firefight_kit::copy_unit`, `tag_repo_build::build::add_closure`).
//! A donor or tag the tree lacks, or a map with no tag memory left for
//! them, stops the build by name; nothing falls back to a smaller map.
use anyhow::{Context, Result, anyhow, bail};
use map::{CacheType, Map, build::TagSet};
use starter_map::Template;
use std::io::Cursor;
use std::path::Path;

/// `bytes` with every tag of `template`'s import added, or `None` when it
/// imports nothing. The second value names each tag and the tags it took.
pub(super) fn add(template: &Template, bytes: &[u8], tree: &Path) -> Result<Option<(Vec<u8>, Vec<String>)>> {
    let donors = template.multiplayer.imported().map_err(|e| anyhow!("{e}"))?;
    if donors.is_empty() {
        return Ok(None);
    }
    if !tree.join("maps").is_dir() {
        bail!(
            "the map imports tags from {} and there is no tag tree at {}: run `h2 tags extract`",
            donors.iter().map(|(d, _)| d.as_str()).collect::<Vec<_>>().join(", "),
            tree.display()
        );
    }
    let mut map = Map::from_reader(Cursor::new(bytes))?;
    let budget = map::writer::max_metadata_size(CacheType::Multiplayer)?;
    let mut set = TagSet::from_map(&mut map).context("the built map cannot carry new tags")?;
    content_kit::blockout::make_index_room(&mut set);
    // A donor's bitmaps name low-detail pictures in its own map's region.
    // Give the set a copy of this map's region (its bitmaps keep their
    // offsets) for `add_closure` to lay the donors' pictures after.
    let h = map.header();
    if set.low_detail.is_none() && h.low_detail_size > 0 {
        let region = bytes
            .get(h.low_detail_offset as usize..(h.low_detail_offset + h.low_detail_size) as usize)
            .context("the built map's low-detail region lies outside it")?
            .to_vec();
        set.low_detail = Some(set.add_raw(region, tag_repo_build::build::RAW_ALIGN));
    }
    let mut report = Vec::new();
    for (donor, keys) in &donors {
        for key in keys {
            let before = set.slots.len();
            firefight_kit::copy_unit(&mut set, tree, &[donor.as_str()], &key.path, key.group, &key.path)
                .with_context(|| format!("importing {} {} from {donor}", key.group, key.path))?;
            report.push(format!("{} {} from {donor}: {} tags", key.group, key.path, set.slots.len() - before));
        }
    }
    let (out, _) = set.build().context("laying out the map with its imports")?;
    let meta = Map::from_reader(Cursor::new(out.as_slice()))?.header().meta_size;
    if meta > budget {
        bail!("with its imports the map needs {meta} B of tag memory and a multiplayer map has {budget} B");
    }
    Ok(Some((out, report)))
}
