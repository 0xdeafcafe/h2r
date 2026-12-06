//! The field registry against the owner's disc. Opt-in: `H2_DISC` names
//! the ISO. Nothing is written anywhere.
//!
//! ```sh
//! H2_DISC=disc/halo2.iso cargo test --release -p tags --test it tag_registry:: -- --ignored --nocapture
//! ```
//!
//! Every group of every tag with metadata on every map has a layout, every
//! tag is at least as long as its root, and every nonempty block or data
//! reference of every element, walked through the registry, points at
//! whole elements inside the metadata.

use tags::bytes::u32_at;
use map::{FourCC, Map};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::BufReader;
use tags::registry::{Kind, Layout, Registry};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Walks `count` elements of `l` at `addr`, each `stride` bytes long, and
/// the fields below `stride` (a retail tag of a group with an engine
/// extension ends at the retail size); returns the elements seen.
#[allow(clippy::too_many_arguments)]
fn walk_to(
    meta: &[u8],
    base: u32,
    l: &Layout,
    stride: u32,
    addr: u32,
    count: u32,
    bad: &mut Vec<String>,
    path: &str,
) -> u64 {
    let mut seen = u64::from(count);
    for i in 0..count {
        let at = (addr - base) as usize + (i * stride) as usize;
        for f in l.fields.iter().filter(|f| f.offset < stride) {
            let o = at + f.offset as usize;
            match &f.kind {
                Kind::Block(child) => {
                    let (n, a) = (u32_at(meta, o), u32_at(meta, o + 4));
                    if n == 0 {
                        continue;
                    }
                    let end = u64::from(a) + u64::from(n) * u64::from(child.size);
                    if a < base || end > u64::from(base) + meta.len() as u64 {
                        bad.push(format!(
                            "{path}.{}[{i}]: {n} elements at {a:#x} outside",
                            f.name
                        ));
                        continue;
                    }
                    seen += walk(meta, base, child, a, n, bad, &format!("{path}.{}", f.name));
                }
                Kind::Data => {
                    let (n, a) = (u32_at(meta, o), u32_at(meta, o + 4));
                    if n != 0
                        && (a < base
                            || u64::from(a) + u64::from(n) > u64::from(base) + meta.len() as u64)
                    {
                        bad.push(format!(
                            "{path}.{}[{i}]: {n} bytes at {a:#x} outside",
                            f.name
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    seen
}

/// Walks `count` whole elements of `l` at `addr`.
fn walk(
    meta: &[u8],
    base: u32,
    l: &Layout,
    addr: u32,
    count: u32,
    bad: &mut Vec<String>,
    path: &str,
) -> u64 {
    walk_to(meta, base, l, l.size, addr, count, bad, path)
}

fn disc_maps(disc: &OsStr) -> Res<Vec<(String, u64, u64)>> {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc)?))?;
    let mut maps = Vec::new();
    for e in iso.entries()? {
        let file = e.path.rsplit(['/', '\\']).next().unwrap_or("");
        if file.ends_with(".map") && !e.is_dir {
            let base = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
            maps.push((file.to_owned(), base, u64::from(e.size)));
        }
    }
    Ok(maps)
}

#[test]
#[ignore = "needs the owner's disc: set H2_DISC"]
fn every_disc_scenario_walks_through_its_definition() -> Res<()> {
    let disc = std::env::var_os("H2_DISC").ok_or("set H2_DISC")?;
    let group = FourCC(*b"scnr");
    let root = Registry::builtin().group(group).expect("scenario layout");
    assert!(
        root.field_at(0x210)
            .is_some_and(|f| f.name == "structure_bsps")
    );
    let mut bad = Vec::new();
    let mut scenarios = 0;
    for (name, base, size) in disc_maps(&disc)? {
        let mut map = Map::from_region(BufReader::new(File::open(&disc)?), base, size)?;
        let Some(scenario) = map.scenario() else { continue };
        scenarios += 1;
        let loc = scenario.location.expect("scenario payload");
        assert!(loc.size >= root.size, "{name}: shorter than the scenario root");
        let space = map.metadata_space().expect("scenario metadata space");
        assert_eq!(loc.space, space, "{name}: scenario outside ordinary metadata");
        let meta = map.read_file_range(space.file_offset, u64::from(space.size))?;
        walk(&meta, space.virtual_base, root, loc.address, 1, &mut bad, &name);
    }
    assert!(scenarios > 0, "disc contains no scenarios");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    Ok(())
}

#[test]
#[ignore = "needs the owner's disc: set H2_DISC"]
fn every_disc_tag_walks_through_the_registry() -> Res<()> {
    let disc = std::env::var_os("H2_DISC").ok_or("set H2_DISC")?;
    let maps = disc_maps(&disc)?;
    let r = Registry::builtin();
    let mut bad = Vec::new();
    let mut by_group: BTreeMap<FourCC, (u64, u64)> = BTreeMap::new();
    for (name, base, size) in &maps {
        let mut m = Map::from_region(BufReader::new(File::open(&disc)?), *base, *size)?;
        let Some(space) = m.metadata_space() else {
            continue;
        };
        let meta = m.read_file_range(space.file_offset, u64::from(space.size))?;
        for t in m.tags().to_vec() {
            let Some(loc) = t.location else { continue };
            if loc.size == 0 {
                continue; // In a shared map: no bytes here.
            }
            if loc.space != space {
                continue; // BSP regions: their own spaces.
            }
            let path = format!(
                "{name}:{}.{}",
                t.name.as_deref().unwrap_or("?"),
                tags::defs::fourcc_text(t.group)
            );
            let Some(l) = r.group(t.group) else {
                bad.push(format!("{path}: no layout"));
                continue;
            };
            // A retail tag of a group with an engine extension ends at the
            // retail size (docs/formats/tags/tag-definitions.md).
            let retail = tags::defs::Defs::builtin()
                .group(t.group)
                .and_then(|d| d.retail)
                .unwrap_or(l.size);
            if loc.size < retail {
                bad.push(format!("{path}: {:#x} bytes, root {retail:#x}", loc.size));
                continue;
            }
            let n = walk_to(
                &meta,
                space.virtual_base,
                l,
                retail,
                loc.address,
                1,
                &mut bad,
                &path,
            );
            let e = by_group.entry(t.group).or_default();
            e.0 += 1;
            e.1 += n;
        }
    }
    for (g, (tags, elements)) in &by_group {
        let c = r.group(*g).unwrap().coverage();
        println!(
            "{:>4}: {tags:>6} tags {elements:>9} elements; fields named {:>4}, unnamed {:>5}",
            tags::defs::fourcc_text(*g),
            c.named_fields,
            c.unnamed_fields
        );
    }
    let c = r.coverage();
    println!(
        "{} groups on the disc; registry {} named fields, {} unnamed",
        by_group.len(),
        c.named_fields,
        c.unnamed_fields
    );
    bad.truncate(50);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    Ok(())
}
