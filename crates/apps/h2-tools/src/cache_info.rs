//! `h2 cache info`: what container a cache file is and what its index holds
//! (docs/formats/map/vista-mcc-container.md), for an Xbox, Halo 2 Vista or MCC map.
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use vista_mcc_map::{VistaMccHeader, VistaMccMap};
use serde_json::{Value, json};

use crate::cache_cmd::HELP;

/// What `info` reports about a cache file, whichever container it is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Info {
    pub container: String,
    pub version: u32,
    pub build: String,
    pub cache_type: String,
    pub name: String,
    pub scenario: String,
    pub file_size: u64,
    pub compressed: bool,
    pub meta_offset: u64,
    pub index_size: u32,
    pub tag_data_size: u32,
    /// Virtual address of the index header.
    pub base: u32,
    pub groups: usize,
    pub slots: usize,
    /// Tags whose data is in this file, by group.
    pub local: BTreeMap<String, usize>,
    /// Entries that name a tag of the shared map.
    pub shared: usize,
    pub strings: usize,
    pub checksum: u32,
    pub checksum_ok: bool,
}

fn cache_type(t: map::CacheType) -> String {
    match t {
        map::CacheType::Campaign => "campaign".into(),
        map::CacheType::Multiplayer => "multiplayer".into(),
        map::CacheType::MainMenu => "main menu".into(),
        map::CacheType::Shared => "shared".into(),
        map::CacheType::SinglePlayerShared => "campaign shared".into(),
        map::CacheType::Unknown(n) => format!("type {n}"),
    }
}

/// Read a Vista/MCC map's facts.
pub(crate) fn vista_mcc_info(file: Vec<u8>) -> Result<Info> {
    let stored = file.len() as u64;
    let map = VistaMccMap::parse(file)?;
    let h = map.header();
    let mut local = BTreeMap::new();
    for t in map.tags().filter(|t| !t.external()) {
        *local.entry(t.group.to_string()).or_insert(0) += 1;
    }
    Ok(Info {
        container: map.kind().label().into(),
        version: map.kind().fields().version,
        build: h.build.clone(),
        cache_type: cache_type(h.cache_type),
        name: h.name.clone(),
        scenario: h.scenario_path.clone(),
        file_size: stored,
        compressed: map.was_compressed(),
        meta_offset: h.meta_offset.into(),
        index_size: h.index_size,
        tag_data_size: h.tag_data_size,
        base: h.mask,
        groups: map.groups().len(),
        slots: map.slots().len(),
        shared: map.tags().filter(|t| map.is_shared(t)).count(),
        local,
        strings: map.string_count(),
        checksum: h.checksum,
        checksum_ok: map.validate_checksum().is_ok(),
    })
}

/// Read an Xbox map's facts.
pub(crate) fn xbox_info(path: &Path) -> Result<Info> {
    let mut map = map::Map::open(path)?;
    let h = map.header().clone();
    let mut local = BTreeMap::new();
    for t in map.tags() {
        *local.entry(t.group.to_string()).or_insert(0) += 1;
    }
    Ok(Info {
        container: "Halo 2 (Xbox)".into(),
        version: h.version,
        build: h.build,
        cache_type: cache_type(h.cache_type),
        name: h.name,
        scenario: h.scenario_path,
        file_size: map.storage_length(),
        compressed: false,
        meta_offset: h.index_offset.into(),
        index_size: h.index_size,
        tag_data_size: h.tag_data_size,
        base: map.index_space().virtual_base,
        groups: map.groups().len(),
        slots: map.index_slots() as usize,
        local,
        shared: 0,
        strings: map.strings().len(),
        checksum: h.checksum,
        checksum_ok: map.validate_checksum().is_ok(),
    })
}

pub(crate) fn text(path: &Path, i: &Info) -> String {
    let tags: usize = i.local.values().sum();
    let build = if i.build.is_empty() { "no build string".to_owned() } else { format!("build {}", i.build) };
    let mut out = format!(
        "{}: {}, cache v{}, {build}\n  {} \"{}\", scenario {}\n",
        path.display(),
        i.container,
        i.version,
        i.cache_type,
        i.name,
        i.scenario,
    );
    out.push_str(&format!(
        "  {:#x} bytes{}; index at {:#x} ({:#x} bytes), tag data {:#x} bytes, addresses from {:#x}\n",
        i.file_size,
        if i.compressed { ", stored compressed" } else { "" },
        i.meta_offset,
        i.index_size,
        i.tag_data_size,
        i.base,
    ));
    out.push_str(&format!(
        "  {} groups; {} slots: {tags} tags here, {} of the shared map, {} empty; {} string ids\n",
        i.groups,
        i.slots,
        i.shared,
        i.slots.saturating_sub(tags + i.shared),
        i.strings,
    ));
    out.push_str(&format!(
        "  checksum {:#010x}: {}\n",
        i.checksum,
        if i.checksum_ok { "matches the file" } else { "does not match the file" }
    ));
    let groups: Vec<String> = i.local.iter().map(|(g, n)| format!("{g} {n}")).collect();
    for row in groups.chunks(10) {
        out.push_str(&format!("  {}\n", row.join(", ")));
    }
    out
}

pub(crate) fn to_json(i: &Info) -> Value {
    json!({
        "container": i.container,
        "version": i.version,
        "build": i.build,
        "type": i.cache_type,
        "name": i.name,
        "scenario": i.scenario,
        "file_size": i.file_size,
        "compressed": i.compressed,
        "meta_offset": i.meta_offset,
        "index_size": i.index_size,
        "tag_data_size": i.tag_data_size,
        "base": i.base,
        "groups": i.groups,
        "slots": i.slots,
        "local": i.local,
        "shared": i.shared,
        "strings": i.strings,
        "checksum": i.checksum,
        "checksum_ok": i.checksum_ok,
    })
}

/// Run `h2 cache info`, given the arguments after `info`.
pub(crate) fn run(args: &[String]) -> Result<()> {
    let (mut path, mut as_json) = (None, false);
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                print!("{}", HELP.render());
                return Ok(());
            }
            a if a.starts_with('-') || path.is_some() => return Err(HELP.unknown(a)),
            a => path = Some(Path::new(a)),
        }
    }
    let path = path.ok_or_else(|| HELP.error("expected a MAP file"))?;
    let file = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    // A Vista/MCC header is told by its version and build string; anything else
    // is the Xbox reader's to accept or refuse.
    let info = match VistaMccHeader::kind_of(&file) {
        Ok(_) => vista_mcc_info(file),
        Err(_) => {
            drop(file);
            xbox_info(path)
        }
    }
    .with_context(|| format!("reading {}", path.display()))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&to_json(&info))?);
    } else {
        print!("{}", text(path, &info));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> Info {
        Info {
            container: "Halo 2 Vista".into(),
            version: 8,
            build: "11081.07.04.30.0934.main".into(),
            cache_type: "multiplayer".into(),
            name: "tiny".into(),
            scenario: "invented\\tiny".into(),
            file_size: 0x9000,
            compressed: false,
            meta_offset: 0x4000,
            index_size: 0x1000,
            tag_data_size: 0x4000,
            base: 0x0140_0000,
            groups: 120,
            slots: 10_002,
            local: BTreeMap::from([("scnr".to_owned(), 1), ("bitm".to_owned(), 2)]),
            shared: 2,
            strings: 40,
            checksum: 0x1234,
            checksum_ok: true,
        }
    }

    #[test]
    fn the_text_counts_local_shared_and_empty_slots() {
        let t = text(Path::new("tiny.map"), &info());
        assert!(t.starts_with("tiny.map: Halo 2 Vista, cache v8, build 11081.07.04.30.0934.main\n"), "{t}");
        assert!(t.contains("10002 slots: 3 tags here, 2 of the shared map, 9997 empty; 40 string ids"), "{t}");
        assert!(t.contains("checksum 0x00001234: matches the file"), "{t}");
        assert!(t.contains("  bitm 2, scnr 1\n"), "{t}");
        let mcc = Info { build: String::new(), compressed: true, checksum_ok: false, ..info() };
        let t = text(Path::new("tiny.map"), &mcc);
        assert!(t.contains("no build string") && t.contains("stored compressed"), "{t}");
        assert!(t.contains("does not match the file"), "{t}");
    }

    #[test]
    fn the_json_carries_every_fact() {
        let v = to_json(&info());
        assert_eq!(v["container"], json!("Halo 2 Vista"));
        assert_eq!(v["local"]["bitm"], json!(2));
        assert_eq!((v["shared"].clone(), v["checksum_ok"].clone()), (json!(2), json!(true)));
    }

    #[test]
    fn a_file_that_is_no_cache_is_refused() {
        assert!(vista_mcc_info(b"not a map".to_vec()).is_err());
    }
}
