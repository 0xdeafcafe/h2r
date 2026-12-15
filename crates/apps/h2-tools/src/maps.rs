//! Disc-backed map commands. Keep their argument handling out of the XBE path.
//! `h2 maps install` writes content offers with the game's installer, so it
//! stays in `h2` (crates/apps/cli/src/maps.rs).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_help::Help;
use map::FourCC;

pub(crate) use cli_common::{disc_map, load_map};

pub(crate) static HELP_MAPS: Help = Help {
    name: "h2 maps",
    usage: &[
        "h2 maps [DISC]",
        "h2 maps install [--data <DIR>] [--disc <DISC>]",
        "h2 maps widen MAP --out <PATH> [--disc <DISC>] [--force]",
    ],
    summary: "List the maps on a disc, with their version, type, size and counts.",
    commands: &[
        ("install", "install the content offers with the game's installer (runs in h2; see h2 maps install --help)"),
        ("widen", "write a map's wide twin: its structures' sections and collision in wgeo tags (see h2 maps widen --help)"),
    ],
    options: &[("--disc <DISC>", "the disc image (default: the default disc)")],
    sections: &[],
    examples: &["h2 maps", "h2 maps disc/halo2.iso"],
    see: &[],
};

pub(crate) static HELP_WIDEN: Help = Help {
    name: "h2 maps widen",
    usage: &["h2 maps widen MAP --out <PATH> [--disc <DISC>] [--force]"],
    summary: "Write a map's wide twin: each structure's render sections, collision BSPs and surface path refs in a wgeo tag, the sbsp cut to its part tables with empty leaf runs, empty collision headers and a MOPP keyed type 7.",
    commands: &[],
    options: &[
        ("--out <PATH>", "the map file to write (refused if it exists, unless --force)"),
        ("--disc <DISC>", "the disc image MAP is read from when it is a name (default: the default disc)"),
        ("--force", "replace an existing file at --out"),
    ],
    sections: &[],
    examples: &[
        "h2 maps widen lockout --out /tmp/wide/lockout.map",
        "H2_MAP_DIR=/tmp/wide h2 play --level lockout",
    ],
    see: &["docs/engine/wide-geometry.md", "docs/apps/h2-tools/cli-tools.md"],
};

pub(crate) static HELP_TAGS: Help = Help {
    name: "h2 tags",
    usage: &[
        "h2 tags MAP [GROUP] [--disc <DISC>]",
        "h2 tags extract|build|reassemble|catalogue|import ...",
        "h2 tags project|edits ...",
    ],
    summary: "List the tags of a map, or work with the tag repository and the tag workspace.",
    commands: &[
        ("MAP [GROUP]", "list a map's tags (MAP is a name or a file; GROUP is a four-letter group)"),
        ("extract", "write every tag of every map into a tag repository"),
        ("build", "build a map from a repository, or a map.toml project"),
        ("reassemble", "rebuild a map from the repository byte for byte, or check all"),
        ("catalogue", "build the repository's asset catalogue and list variants"),
        ("import", "import a WAV or PNG into a package"),
        ("project", "list, show and build the workspace's map projects"),
        ("edits", "list, check and write tag edit files"),
    ],
    options: &[("--disc <DISC>", "the disc image (default: the default disc)")],
    sections: &[],
    examples: &["h2 tags lockout", "h2 tags lockout bitm", "h2 tags extract --help"],
    see: &["docs/formats/tags/tag-repo.md"],
};

pub(crate) static HELP_TAG: Help = Help {
    name: "h2 tag",
    usage: &["h2 tag MAP TAG [GROUP] [--lenient] [--disc <DISC>]"],
    summary: "Print one tag of a map, decoded.",
    commands: &[],
    options: &[
        ("--disc <DISC>", "the disc image (default: the default disc)"),
        ("--lenient", "keep a tag whose layout does not check, with warnings"),
    ],
    sections: &[],
    examples: &["h2 tag lockout scenarios\\multi\\lockout\\lockout scnr"],
    see: &[],
};

pub(super) fn run(command: &str, args: Vec<String>) -> Result<()> {
    if command == "maps" && args.first().map(String::as_str) == Some("widen") {
        return widen(&args[1..]);
    }
    let help = match command {
        "maps" => &HELP_MAPS,
        "tags" => &HELP_TAGS,
        _ => &HELP_TAG,
    };
    let mut args = args.into_iter();
    let mut positional = Vec::new();
    let mut disc = None;
    let mut mode = tags::DecodeMode::Strict;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--lenient" if command == "tag" => mode = tags::DecodeMode::Lenient,
            "--disc" => {
                if disc.is_some() {
                    return Err(help.error("--disc specified twice"));
                }
                disc = Some(PathBuf::from(
                    args.next().ok_or_else(|| help.error("--disc requires an ISO path"))?,
                ));
            }
            "-h" | "--help" => {
                print!("{}", help.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(help.unknown(a)),
            _ => positional.push(arg),
        }
    }
    match (command, positional.as_slice()) {
        ("maps", []) => list_maps(&disc.map(Ok).unwrap_or_else(super::default_disc)?),
        ("maps", [path]) if disc.is_none() => list_maps(Path::new(path)),
        ("tags", [name]) => list_tags(name, None, disc),
        ("tags", [name, group]) => list_tags(name, Some(group.parse()?), disc),
        ("tag", [name, tag]) => dump_tag(name, tag, None, disc, mode),
        ("tag", [name, tag, group]) => dump_tag(name, tag, Some(group.parse()?), disc, mode),
        _ => Err(help.error(match command {
            "maps" => "`h2 maps` takes at most one disc",
            "tags" => "`h2 tags` takes a map and an optional group",
            _ => "`h2 tag` takes a map, a tag name and an optional group",
        })),
    }
}

/// `h2 maps widen`: the map's wide twin (`level_geo::twin::write`,
/// docs/engine/wide-geometry.md, "The twin") with its collision
/// ([`TwinCollision`]) written to `--out`.
fn widen(args: &[String]) -> Result<()> {
    let help = &HELP_WIDEN;
    let (mut map, mut out, mut disc, mut force) = (None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().ok_or_else(|| help.error("--out needs a path"))?)),
            "--disc" => disc = Some(PathBuf::from(it.next().ok_or_else(|| help.error("--disc needs an ISO path"))?)),
            "--force" => force = true,
            "-h" | "--help" => {
                print!("{}", help.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(help.unknown(a)),
            _ if map.is_none() => map = Some(a.clone()),
            _ => return Err(help.error("`h2 maps widen` takes one map")),
        }
    }
    let map = map.ok_or_else(|| help.error("name a map: a disc map or a .map file"))?;
    let out = out.ok_or_else(|| help.error("--out names the twin's file"))?;
    if out.exists() && !force {
        return Err(help.error(&format!("{} exists; --force replaces it", out.display())));
    }
    if Path::new(&map).is_file() && std::fs::canonicalize(&map).ok() == std::fs::canonicalize(&out).ok() {
        return Err(help.error("--out is the source map"));
    }
    let mut source = load_map(&map, disc)?;
    let twin = level_geo::twin::write(&mut source, Some(&TwinCollision)).map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&out, &twin.bytes)?;
    for s in &twin.structures {
        println!(
            "structure {}: {} sections, {} vertices, {} indices, render block {} bytes",
            s.slot, s.sections, s.vertices, s.indices, s.render_bytes
        );
        for u in &s.undecoded {
            println!("  left out (does not decode): {u}");
        }
        if let Some(c) = &s.collision {
            let refs = c.path_refs.map_or_else(|| "no pathfinding block, no path refs".to_owned(), |n| format!("{n} path refs"));
            println!(
                "  collision block {} bytes ({} structure surfaces); MOPP {} bytes at {:#010x} keying {} of {} collidables; {refs}",
                c.block_bytes, c.surfaces, c.mopp_bytes, c.mopp_address, c.keyed, c.collidables
            );
            if c.breakable > 0 {
                println!("  {} breakable surfaces made solid: a wide BSP holds none", c.breakable);
            }
            if c.ringless > 0 {
                println!("  {} surfaces with no ring the guest decode reads: no polygon, not keyed", c.ringless);
            }
        }
    }
    println!("{}: {} bytes, checksum {:#010x}", out.display(), twin.bytes.len(), twin.checksum);
    Ok(())
}

/// The twin's collision writer: `sim_collision_bridge::wide_twin`, the
/// codec `level_geo::twin` has no dependency on.
struct TwinCollision;

impl level_geo::twin::CollisionWriter for TwinCollision {
    fn write(
        &self,
        bsps: &[level_geo::wide_bsp::WideBsp],
        placements: &[level_geo::wide_bsp::WidePlacement],
        limits: &level_geo::GeoLimits,
    ) -> Result<level_geo::twin::Collision, level_geo::store::Error> {
        let c = sim_collision_bridge::wide_twin::collision_from_source(bsps, placements, limits)?;
        Ok(level_geo::twin::Collision {
            block: c.block,
            mopp: c.mopp,
            surfaces: c.surfaces,
            collidables: c.collidables,
            keyed: c.keyed,
            breakable: c.breakable,
            ringless: c.ringless,
        })
    }
}

fn list_maps(path: &Path) -> Result<()> {
    let mut iso = super::open_iso(path)?;
    println!(
        "{:<28} {:>3} {:<18} {:>10} {:>6} {:>7}  build",
        "map", "ver", "type", "bytes", "tags", "strings"
    );
    let mut count = 0;
    let mut total = 0;
    for entry in iso
        .entries()?
        .iter()
        .filter(|e| !e.is_dir && e.path.to_ascii_lowercase().ends_with(".map"))
    {
        let map = disc_map(path, iso.partition_offset(), entry)?;
        let h = map.header();
        println!(
            "{:<28} {:>3} {:<18} {:>10} {:>6} {:>7}  {}",
            entry.path.rsplit('/').next().unwrap_or(&entry.path),
            h.version,
            format!("{:?}", h.cache_type),
            h.file_size,
            map.tags().len(),
            map.strings().len(),
            h.build
        );
        count += 1;
        total += map.tags().len();
    }
    println!("{count} maps, {total} tag entries (shared identities counted per map)");
    Ok(())
}

fn list_tags(name: &str, group: Option<FourCC>, disc: Option<PathBuf>) -> Result<()> {
    let map = load_map(name, disc)?;
    let mut counts = BTreeMap::<FourCC, usize>::new();
    let mut shown = 0;
    println!("datum       group  file offset      bytes  name");
    for tag in map.tags() {
        *counts.entry(tag.group).or_default() += 1;
        if group.is_some_and(|g| tag.group != g) {
            continue;
        }
        let (offset, size) = match tag.location {
            Some(loc) => (format!("{:#010x}", loc.file_offset()?), loc.size),
            None => ("absent".to_owned(), 0),
        };
        println!(
            "{}  {}   {:>10}  {:>9}  {}",
            tag.id,
            tag.group,
            offset,
            size,
            tag.name.as_deref().unwrap_or("<unnamed>")
        );
        shown += 1;
    }
    println!("\ngroup counts (whole map)");
    for (class, count) in counts {
        println!("  {class}  {count}");
    }
    println!(
        "{shown} shown, {} total tags, {} index slots",
        map.tags().len(),
        map.index_slots()
    );
    Ok(())
}

fn dump_tag(
    name: &str,
    tag_name: &str,
    group: Option<FourCC>,
    disc: Option<PathBuf>,
    mode: tags::DecodeMode,
) -> Result<()> {
    let mut map = load_map(name, disc)?;
    let query = match group {
        Some(group) => map::TagQuery::NameInGroup(tag_name, group),
        None => map::TagQuery::Name(tag_name),
    };
    let id = map.tag(query)?.id;
    let decoded = tags::DecodedTag::read_with_mode(&mut map, id, mode)?;
    println!("{} {} {}", decoded.id, decoded.group, tag_name);
    println!("{:#?}", decoded.data);
    println!("Structural checks: {:?}", decoded.validation);
    for warning in &decoded.warnings {
        println!(
            "warning: {}.{} {:?}: preserved, layout and bounds unverified",
            warning.record, warning.field, warning.block
        );
    }
    println!(
        "Bitmap resource locations are decoded; external files are not opened by this command."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP_MAPS, super::HELP_TAGS, super::HELP_TAG, super::HELP_WIDEN], &[]);
    }

    #[test]
    fn lenient_is_an_explicit_single_tag_option() {
        assert!(super::run("tag", vec!["--lenient".into(), "--help".into()]).is_ok());
        for command in ["maps", "tags"] {
            assert!(super::run(command, vec!["--lenient".into(), "--help".into()]).is_err());
        }
    }
}
